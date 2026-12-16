//! Global hotkeys, microsecond-fast `WH_KEYBOARD_LL`/`WH_MOUSE_LL`, RawInput Esc
//! liveness check, AltGr fake-Ctrl filter, CJK IME shortcut selection, and UIPI
//! elevated foreground detection (§6.5).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Instant;

use freefall_client_core::protocol::Point;
use freefall_client_core::safety::{KillSwitch, UserEvent, UserEventKind};
use freefall_ui_core::arbiter_ext::{
    ALTGR_FAKE_CTRL_SCAN, EVENT_TAG, ExtendedInput, ExtendedInputKind, VK_ESCAPE, VK_LCONTROL,
};
use freefall_ui_core::shortcuts::{HookAction, HookKeyTracker, Modifiers, Shortcut};

pub const ELEVATED_FOREGROUND_MESSAGE: &str =
    "An administrator window is in front. Windows won't let Orbit type there or see Esc. Click another window first.";
pub const HOOK_LOST_MESSAGE: &str = "Orbit lost its emergency stop and stopped.";

/// Checks if a HKL language identifier corresponds to Chinese (0x04), Japanese (0x11), or Korean (0x12).
pub const fn is_cjk_lang_id(lang_id: u16) -> bool {
    let primary = lang_id & 0x03FF;
    matches!(primary, 0x04 | 0x11 | 0x12)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivenessAction {
    Ok,
    Reinstall,
    FailClosed,
}

/// Cross-checks hardware RawInput Esc events (`hDevice != NULL`) against
/// `WH_KEYBOARD_LL` observations (§6.5): dead > 50 ms triggers reinstall;
/// dead twice within 10 s fails closed.
#[derive(Debug, Default)]
pub struct EscLivenessGuard {
    pending_raw_esc_s: Option<f64>,
    last_hook_esc_s: Option<f64>,
    reinstall_times_s: VecDeque<f64>,
}

impl EscLivenessGuard {
    pub fn on_raw_esc(&mut self, t_s: f64) {
        // If hook already observed an Esc very recently, it's matched.
        if let Some(ht) = self.last_hook_esc_s
            && (t_s - ht).abs() <= 0.050
        {
            self.pending_raw_esc_s = None;
            return;
        }
        self.pending_raw_esc_s = Some(t_s);
    }

    pub fn on_hook_esc(&mut self, t_s: f64) {
        self.last_hook_esc_s = Some(t_s);
        if let Some(rt) = self.pending_raw_esc_s
            && (t_s - rt).abs() <= 0.080
        {
            self.pending_raw_esc_s = None;
        }
    }

    pub fn check(&mut self, now_s: f64) -> LivenessAction {
        let Some(rt) = self.pending_raw_esc_s else {
            return LivenessAction::Ok;
        };
        if now_s - rt <= 0.050 {
            return LivenessAction::Ok;
        }
        self.pending_raw_esc_s = None;
        while let Some(&front) = self.reinstall_times_s.front() {
            if now_s - front > 10.0 {
                self.reinstall_times_s.pop_front();
            } else {
                break;
            }
        }
        self.reinstall_times_s.push_back(now_s);
        if self.reinstall_times_s.len() >= 2 {
            LivenessAction::FailClosed
        } else {
            LivenessAction::Reinstall
        }
    }
}

#[derive(Debug, Clone)]
pub enum HotkeyEvent {
    TalkDown,
    TalkUp(Point),
    OpenCommandBox,
    SingleEscape,
    DoubleEscape,
    TakeoverInput(ExtendedInput),
    UserActivity(UserEvent),
    HookLost(&'static str),
}

#[cfg(windows)]
mod win_hotkeys {
    use super::*;
    use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{
        GetCurrentThreadId, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyboardLayoutList, HKL, VK_CONTROL, VK_LSHIFT, VK_MENU,
        VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_SHIFT,
    };
    use windows::Win32::UI::Input::{
        GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
        RIDEV_INPUTSINK, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW,
        GetWindowThreadProcessId, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSG,
        MSLLHOOKSTRUCT, PostThreadMessageW, SetWindowsHookExW, TranslateMessage,
        UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_APP, WM_KEYDOWN, WM_KEYUP,
        WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN,
        WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    const WM_REINSTALL_HOOKS: u32 = WM_APP + 61;

    static START_CLOCK: OnceLock<Instant> = OnceLock::new();
    static SINK: OnceLock<Mutex<Option<Sender<HotkeyEvent>>>> = OnceLock::new();
    static TRACKER: OnceLock<Mutex<HookKeyTracker>> = OnceLock::new();
    static KILL_SWITCH: OnceLock<Mutex<KillSwitch>> = OnceLock::new();
    static LAST_HOOK_ESC_MS: AtomicI64 = AtomicI64::new(-1);
    static TALK_VK: AtomicU32 = AtomicU32::new(0x20); // VK_SPACE
    static TALK_MODS: AtomicU32 = AtomicU32::new(0x01); // Ctrl
    static OPEN_VK: AtomicU32 = AtomicU32::new(0x20);
    static OPEN_MODS: AtomicU32 = AtomicU32::new(0x05); // Ctrl | Shift
    static HOOK_DEAD: AtomicBool = AtomicBool::new(false);
    static LAST_MOD_BITS: AtomicU32 = AtomicU32::new(0);

    fn elapsed_s() -> f64 {
        START_CLOCK.get_or_init(Instant::now).elapsed().as_secs_f64()
    }

    fn emit(ev: HotkeyEvent) {
        if let Some(m) = SINK.get()
            && let Ok(g) = m.lock()
            && let Some(tx) = g.as_ref()
        {
            let _ = tx.send(ev);
        }
    }

    fn encode_mods(m: Modifiers) -> u32 {
        (m.ctrl as u32)
            | ((m.alt as u32) << 1)
            | ((m.shift as u32) << 2)
            | ((m.win as u32) << 3)
    }

    fn decode_mods(bits: u32) -> Modifiers {
        Modifiers {
            ctrl: (bits & 1) != 0,
            alt: (bits & 2) != 0,
            shift: (bits & 4) != 0,
            win: (bits & 8) != 0,
        }
    }

    unsafe fn current_modifiers() -> Modifiers {
        unsafe {
            let down = |vk: u16| (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0;
            Modifiers {
                ctrl: down(VK_CONTROL.0) || down(VK_LCONTROL) || down(VK_RCONTROL.0),
                alt: down(VK_MENU.0) || down(0xA4) || down(VK_RMENU.0),
                shift: down(VK_SHIFT.0) || down(VK_LSHIFT.0) || down(VK_RSHIFT.0),
                win: down(0x5B) || down(0x5C),
            }
        }
    }

    unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            if k.dwExtraInfo == EVENT_TAG as usize {
                return unsafe { CallNextHookEx(None, code, wparam, lparam) };
            }
            let scan_full = k.scanCode
                | if (k.flags.0 & LLKHF_EXTENDED.0) != 0 {
                    0x200
                } else {
                    0
                };
            // §6.5: Ignore fake LeftCtrl emitted before RightAlt on AltGr keyboards.
            if k.vkCode as u16 == VK_LCONTROL && (k.scanCode == ALTGR_FAKE_CTRL_SCAN || scan_full == ALTGR_FAKE_CTRL_SCAN) {
                return unsafe { CallNextHookEx(None, code, wparam, lparam) };
            }

            let is_down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let is_up = matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP);
            let vk = k.vkCode as u16;
            let t = elapsed_s();
            let mods = unsafe { current_modifiers() };
            let mod_bits = encode_mods(mods);

            if is_down && vk == VK_ESCAPE {
                LAST_HOOK_ESC_MS.store((t * 1000.0) as i64, Ordering::Relaxed);
                let killed = KILL_SWITCH
                    .get_or_init(|| Mutex::new(KillSwitch::default()))
                    .lock()
                    .map(|mut ks| ks.on_escape(t))
                    .unwrap_or(false);
                emit(if killed {
                    HotkeyEvent::DoubleEscape
                } else {
                    HotkeyEvent::SingleEscape
                });
                emit(HotkeyEvent::UserActivity(UserEvent {
                    t,
                    tag: k.dwExtraInfo as i64,
                    kind: UserEventKind::KeyDown { escape: true },
                }));
                return unsafe { CallNextHookEx(None, code, wparam, lparam) };
            }

            if is_down || is_up {
                let talk = Shortcut::new(
                    TALK_VK.load(Ordering::Relaxed) as u16,
                    decode_mods(TALK_MODS.load(Ordering::Relaxed)),
                );
                let open = Shortcut::new(
                    OPEN_VK.load(Ordering::Relaxed) as u16,
                    decode_mods(OPEN_MODS.load(Ordering::Relaxed)),
                );
                let action = TRACKER
                    .get_or_init(|| Mutex::new(HookKeyTracker::default()))
                    .lock()
                    .map(|mut tr| tr.on_key_event(is_down, vk, mods, talk, Some(open)))
                    .unwrap_or(HookAction::Pass);

                match action {
                    HookAction::SwallowAndTriggerTalkDown => {
                        emit(HotkeyEvent::TalkDown);
                        return LRESULT(1);
                    }
                    HookAction::SwallowOnly => {
                        return LRESULT(1);
                    }
                    HookAction::SwallowAndTriggerTalkUp => {
                        let mut pt = POINT::default();
                        let _ = unsafe { GetCursorPos(&mut pt) };
                        emit(HotkeyEvent::TalkUp(Point {
                            x: pt.x as f64,
                            y: pt.y as f64,
                        }));
                        return LRESULT(1);
                    }
                    HookAction::PassAndTriggerOpen => {
                        emit(HotkeyEvent::OpenCommandBox);
                    }
                    HookAction::Pass => {}
                }

                // Ignore redundant modifier state events when logical state didn't change (§6.5).
                let is_mod = freefall_ui_core::shortcuts::is_modifier_vk(vk);
                let prev_mod = LAST_MOD_BITS.swap(mod_bits, Ordering::Relaxed);
                if !(is_mod && prev_mod == mod_bits) {
                    emit(HotkeyEvent::TakeoverInput(ExtendedInput {
                        kind: if is_down {
                            if is_mod {
                                ExtendedInputKind::ModifierChange
                            } else {
                                ExtendedInputKind::KeyDown
                            }
                        } else {
                            ExtendedInputKind::KeyUp
                        },
                        vk,
                        scan_code: k.scanCode,
                        tag: k.dwExtraInfo as i64,
                        time_s: t,
                        x: None,
                        y: None,
                        modifier_bits: Some(mod_bits),
                    }));
                    if is_down && !is_mod {
                        emit(HotkeyEvent::UserActivity(UserEvent {
                            t,
                            tag: k.dwExtraInfo as i64,
                            kind: UserEventKind::KeyDown { escape: false },
                        }));
                    }
                }
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let m = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            if m.dwExtraInfo == EVENT_TAG as usize {
                return unsafe { CallNextHookEx(None, code, wparam, lparam) };
            }
            let t = elapsed_s();
            let msg = wparam.0 as u32;
            let kind = match msg {
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => ExtendedInputKind::MouseDown,
                WM_MOUSEWHEEL => ExtendedInputKind::Scroll,
                WM_MOUSEMOVE => ExtendedInputKind::MouseMove,
                _ => return unsafe { CallNextHookEx(None, code, wparam, lparam) },
            };
            emit(HotkeyEvent::TakeoverInput(ExtendedInput {
                kind,
                vk: 0,
                scan_code: 0,
                tag: m.dwExtraInfo as i64,
                time_s: t,
                x: Some(m.pt.x as f64),
                y: Some(m.pt.y as f64),
                modifier_bits: None,
            }));
            if kind != ExtendedInputKind::MouseMove {
                let ukind = match kind {
                    ExtendedInputKind::Scroll => UserEventKind::Scroll,
                    _ => UserEventKind::MouseDown,
                };
                emit(HotkeyEvent::UserActivity(UserEvent {
                    t,
                    tag: m.dwExtraInfo as i64,
                    kind: ukind,
                }));
            }
        }
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    pub struct HotkeyController {
        rx: Receiver<HotkeyEvent>,
        thread_id: u32,
        join: Option<JoinHandle<()>>,
        liveness: EscLivenessGuard,
    }

    impl HotkeyController {
        pub fn start(talk: Shortcut, open: Shortcut) -> Result<Self, String> {
            Self::set_shortcuts(talk, open);
            let (tx, rx) = channel();
            *SINK
                .get_or_init(|| Mutex::new(None))
                .lock()
                .map_err(|_| "hotkey sink poisoned")? = Some(tx);
            let _ = elapsed_s();
            let (ready_tx, ready_rx) = channel::<Result<u32, String>>();
            let join = std::thread::Builder::new()
                .name("freefall-hotkeys".into())
                .spawn(move || unsafe {
                    let hmod = GetModuleHandleW(None).ok().map(|m| HINSTANCE(m.0));
                    let mut kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), hmod, 0);
                    let mut ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), hmod, 0);
                    if kb.is_err() || ms.is_err() {
                        if let Ok(h) = kb {
                            let _ = UnhookWindowsHookEx(h);
                        }
                        if let Ok(h) = ms {
                            let _ = UnhookWindowsHookEx(h);
                        }
                        let _ = ready_tx.send(Err("cannot install global input hooks".into()));
                        return;
                    }
                    let tid = GetCurrentThreadId();
                    let _ = ready_tx.send(Ok(tid));
                    let mut msg = MSG::default();
                    loop {
                        let r = GetMessageW(&mut msg, None, 0, 0).0;
                        if r <= 0 {
                            HOOK_DEAD.store(true, Ordering::Relaxed);
                            emit(HotkeyEvent::HookLost(HOOK_LOST_MESSAGE));
                            break;
                        }
                        if msg.message == WM_REINSTALL_HOOKS {
                            if let Ok(h) = kb {
                                let _ = UnhookWindowsHookEx(h);
                            }
                            if let Ok(h) = ms {
                                let _ = UnhookWindowsHookEx(h);
                            }
                            kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), hmod, 0);
                            ms = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), hmod, 0);
                            if kb.is_err() || ms.is_err() {
                                emit(HotkeyEvent::HookLost(HOOK_LOST_MESSAGE));
                            }
                            continue;
                        }
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if let Ok(h) = kb {
                        let _ = UnhookWindowsHookEx(h);
                    }
                    if let Ok(h) = ms {
                        let _ = UnhookWindowsHookEx(h);
                    }
                })
                .map_err(|e| format!("spawn hotkey thread: {e}"))?;

            let tid = ready_rx
                .recv()
                .map_err(|_| "hotkey thread aborted".to_string())??;

            Ok(Self {
                rx,
                thread_id: tid,
                join: Some(join),
                liveness: EscLivenessGuard::default(),
            })
        }

        pub fn set_shortcuts(talk: Shortcut, open: Shortcut) {
            TALK_VK.store(talk.vk as u32, Ordering::Relaxed);
            TALK_MODS.store(encode_mods(talk.modifiers), Ordering::Relaxed);
            OPEN_VK.store(open.vk as u32, Ordering::Relaxed);
            OPEN_MODS.store(encode_mods(open.modifiers), Ordering::Relaxed);
        }

        pub fn register_raw_input_esc(hwnd: HWND) -> bool {
            let dev = [RAWINPUTDEVICE {
                usUsagePage: 0x01,
                usUsage: 0x06,
                dwFlags: RIDEV_INPUTSINK,
                hwndTarget: hwnd,
            }];
            unsafe {
                RegisterRawInputDevices(&dev, std::mem::size_of::<RAWINPUTDEVICE>() as u32).is_ok()
            }
        }

        pub fn on_wm_input(&mut self, hraw: HRAWINPUT) {
            let mut size = 0u32;
            let hdr_sz = std::mem::size_of::<RAWINPUTHEADER>() as u32;
            unsafe {
                if GetRawInputData(hraw, RID_INPUT, None, &mut size, hdr_sz) != 0 || size == 0 {
                    return;
                }
                let mut buf = vec![0u8; size as usize];
                if GetRawInputData(
                    hraw,
                    RID_INPUT,
                    Some(buf.as_mut_ptr() as *mut _),
                    &mut size,
                    hdr_sz,
                ) != size
                {
                    return;
                }
                if buf.len() < std::mem::size_of::<RAWINPUT>() {
                    return;
                }
                let raw = &*(buf.as_ptr() as *const RAWINPUT);
                if raw.header.dwType == RIM_TYPEKEYBOARD.0 && !raw.header.hDevice.is_invalid() {
                    let kb = raw.data.keyboard;
                    if kb.VKey == VK_ESCAPE && (kb.Flags & 0x01) == 0 {
                        let t = elapsed_s();
                        let last_hk = LAST_HOOK_ESC_MS.load(Ordering::Relaxed);
                        if last_hk >= 0 {
                            self.liveness.on_hook_esc(last_hk as f64 / 1000.0);
                        }
                        self.liveness.on_raw_esc(t);
                    }
                }
            }
        }

        pub fn check_liveness(&mut self) -> LivenessAction {
            let now = elapsed_s();
            let last_hk = LAST_HOOK_ESC_MS.load(Ordering::Relaxed);
            if last_hk >= 0 {
                self.liveness.on_hook_esc(last_hk as f64 / 1000.0);
            }
            let act = self.liveness.check(now);
            if act == LivenessAction::Reinstall {
                unsafe {
                    let _ = PostThreadMessageW(
                        self.thread_id,
                        WM_REINSTALL_HOOKS,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            act
        }

        pub fn drain(&self) -> Vec<HotkeyEvent> {
            self.rx.try_iter().collect()
        }

        pub fn stop(&mut self) {
            if self.thread_id != 0 {
                unsafe {
                    let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
                }
                self.thread_id = 0;
            }
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    impl Drop for HotkeyController {
        fn drop(&mut self) {
            self.stop();
        }
    }

    pub fn is_cjk_ime_installed() -> bool {
        let n = unsafe { GetKeyboardLayoutList(None) };
        if n <= 0 {
            return false;
        }
        let mut list = vec![HKL::default(); n as usize];
        let got = unsafe { GetKeyboardLayoutList(Some(&mut list)) };
        list.into_iter().take(got.max(0) as usize).any(|hkl| {
            let lang = (hkl.0 as usize & 0xFFFF) as u16;
            is_cjk_lang_id(lang)
        })
    }

    pub fn foreground_is_elevated() -> bool {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_invalid() {
                return false;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid == 0 {
                return false;
            }
            let Ok(proc_h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                // Access denied inspecting foreground process often implies higher integrity/PPL.
                return true;
            };
            let mut tok = HANDLE::default();
            let elevated = if OpenProcessToken(proc_h, TOKEN_QUERY, &mut tok).is_ok() {
                let mut te = TOKEN_ELEVATION::default();
                let mut ret_len = 0u32;
                let ok = GetTokenInformation(
                    tok,
                    TokenElevation,
                    Some(&mut te as *mut TOKEN_ELEVATION as *mut _),
                    std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                    &mut ret_len,
                )
                .is_ok();
                let _ = windows::Win32::Foundation::CloseHandle(tok);
                ok && te.TokenIsElevated != 0
            } else {
                false
            };
            let _ = windows::Win32::Foundation::CloseHandle(proc_h);
            elevated
        }
    }
}

#[cfg(windows)]
pub use win_hotkeys::*;

#[cfg(not(windows))]
pub fn is_cjk_ime_installed() -> bool {
    false
}

#[cfg(not(windows))]
pub fn foreground_is_elevated() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_ime_lang_detection_covers_zh_ja_ko() {
        assert!(is_cjk_lang_id(0x0804)); // zh-CN
        assert!(is_cjk_lang_id(0x0404)); // zh-TW
        assert!(is_cjk_lang_id(0x0411)); // ja-JP
        assert!(is_cjk_lang_id(0x0412)); // ko-KR
        assert!(!is_cjk_lang_id(0x0409)); // en-US
    }

    #[test]
    fn esc_liveness_guard_reinstalls_then_fails_closed_on_second_miss_within_10s() {
        let mut g = EscLivenessGuard::default();
        // Normal case: raw Esc matched by hook Esc within 50 ms.
        g.on_raw_esc(1.0);
        g.on_hook_esc(1.01);
        assert_eq!(g.check(1.06), LivenessAction::Ok);

        // First miss -> Reinstall.
        g.on_raw_esc(2.0);
        assert_eq!(g.check(2.06), LivenessAction::Reinstall);

        // Second miss within 10 s -> FailClosed.
        g.on_raw_esc(5.0);
        assert_eq!(g.check(5.06), LivenessAction::FailClosed);
    }
}
