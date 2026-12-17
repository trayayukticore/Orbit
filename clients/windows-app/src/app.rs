//! Desktop application coordinator (`app.rs`):
//! - Single-instance mutex (`Local\Orbit.Singleton`) + `WM_COPYDATA` open handoff.
//! - Settings & task history persistence in `%LOCALAPPDATA%\Orbit\`.
//! - Supervised brain lifecycle + `Client<WsTransport>` + `WinCaptureStream` session thread.
//! - Tray icon, Popover, Settings, Onboarding, History, Share Disclosure WebView2 windows.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use freefall_ui_core::settings::Settings;

use crate::secrets;

pub const SINGLETON_MUTEX: &str = r"Local\Orbit.Singleton";
pub const COPYDATA_OPEN_TAG: usize = 0x4646_4F50; // "FFOP"

pub fn settings_path() -> PathBuf {
    secrets::local_app_dir().join("settings.json")
}

pub fn history_path() -> PathBuf {
    secrets::local_app_dir().join("history.json")
}

pub fn load_settings() -> Settings {
    let path = settings_path();
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Settings::default();
    };
    Settings::from_json_str(&raw).unwrap_or_default()
}

pub fn save_settings(s: &Settings) -> Result<(), String> {
    let dir = secrets::local_app_dir();
    secrets::ensure_private_dir(&dir)?;
    let path = settings_path();
    let json = serde_json::to_string_pretty(s).map_err(|e| format!("serialize settings: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("write settings: {e}"))
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(windows)]
mod win_app {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use std::sync::mpsc::{self, Receiver, Sender};

    use freefall_client_core::backend::Capture;
    use freefall_client_core::fakes;
    use freefall_client_core::privacy::CaptureScope;
    use freefall_client_core::protocol::{LiveStart, Mode};
    use freefall_client_core::safety::{ConfirmPolicy, UserEvent};
    use freefall_client_core::transport::WsTransport;
    use freefall_client_core::{Client, ClientConfig, UiCommand, UiEvent, UiSink};
    use freefall_ui_core::arbiter_ext::{
        ArbiterDecision, ExtendedArbiter, PointerTolerance, TalkAction, TalkHold, TalkPhase,
    };
    use freefall_ui_core::buddy::BuddyState;
    use freefall_ui_core::disclosure::{self, CaptureMode, Consent};
    use freefall_ui_core::onboarding::{
        CheckState, ConnectedChecks, FirstRunStep, OnboardingFacts, OnboardingFlow,
        PermissionChecks,
    };
    use freefall_ui_core::settings::{
        AppMode, SpeechEngineKind, brain_launch, chatgpt_plan, memory::MemoryContents,
        model_choice,
        task_book::{self, StepStatus, TaskRecord, TaskStep, TaskUpdate},
    };
    use freefall_windows::win::capture::WinCaptureStream;
    use serde_json::{Value, json};
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
        SetProcessDpiAwarenessContext,
    };
    use windows::Win32::UI::Input::HRAWINPUT;
    use windows::Win32::UI::Shell::NIN_SELECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GWLP_USERDATA, GetMessageW,
        GetWindowLongPtrW, PBT_APMSUSPEND, PostMessageW, PostQuitMessage, RegisterClassW,
        SendMessageW, SetTimer, SetWindowLongPtrW, TranslateMessage, WM_APP, WM_COPYDATA,
        WM_DESTROY, WM_INPUT, WM_POWERBROADCAST, WM_RBUTTONUP, WM_TIMER, WM_WTSSESSION_CHANGE,
        WNDCLASSW, WS_OVERLAPPEDWINDOW, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };
    use windows::core::PCWSTR;

    use crate::audio::capture::{CaptureAudioEvent, MicCaptureHandle, list_capture_devices};
    use crate::audio::render::AudioRenderThread;
    use crate::audio::tts::{TtsEngine, list_voices};
    use crate::autostart;
    use crate::brain::{BrainLaunchConfig, BrainStatus, BrainSupervisor, ProviderCheck};
    use crate::draw_controller::{DrawController, DrawOutcome};
    use crate::hotkeys::{
        ELEVATED_FOREGROUND_MESSAGE, HotkeyController, HotkeyEvent, LivenessAction,
        foreground_is_elevated, is_cjk_ime_installed,
    };
    use crate::ipc::{PageAction, encode_host_message, parse_message};
    use crate::overlay::{OverlayCommand, OverlayController, OverlayEvent, UiaNotifier};
    use crate::popover::{PopoverToggleGuard, position_for_tray};
    use crate::power;
    use crate::tray::{
        MENU_HISTORY, MENU_OPEN, MENU_QUIT, MENU_SETTINGS, MENU_UPDATE, TrayIcon,
        WM_TRAY_CALLBACK, register_taskbar_created,
    };
    use crate::windows_ui::{
        ChromeKind, ChromeWindow, WM_HOST_ACTION, WM_POPOVER_DEACTIVATED, should_use_solid_surface,
    };

    const WM_SESSION_EVENT: u32 = WM_APP + 30;
    const TIMER_MAINTENANCE_ID: usize = 1;

    fn wide_z(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    fn speed_from_factor(f: f64) -> freefall_ui_core::theme::buddy::Speed {
        if f < 0.8 {
            freefall_ui_core::theme::buddy::Speed::Slow
        } else if f > 1.25 {
            freefall_ui_core::theme::buddy::Speed::Fast
        } else {
            freefall_ui_core::theme::buddy::Speed::Normal
        }
    }

    fn pointer_tol_from_setting(
        p: freefall_ui_core::settings::PointerTolerancePreset,
    ) -> PointerTolerance {
        match p {
            freefall_ui_core::settings::PointerTolerancePreset::Sensitive => {
                PointerTolerance::Sensitive
            }
            freefall_ui_core::settings::PointerTolerancePreset::Assistive => {
                PointerTolerance::Assistive
            }
            freefall_ui_core::settings::PointerTolerancePreset::Standard => {
                PointerTolerance::Standard
            }
        }
    }

    fn current_foreground_rect() -> Option<freefall_ui_core::draw::Rect> {
        let mut r = windows::Win32::Foundation::RECT::default();
        unsafe {
            let fg = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
            if fg.is_invalid()
                || windows::Win32::UI::WindowsAndMessaging::GetWindowRect(fg, &mut r).is_err()
            {
                return None;
            }
        }
        Some(freefall_ui_core::draw::Rect::new(
            r.left as f64,
            r.top as f64,
            (r.right - r.left).max(1) as f64,
            (r.bottom - r.top).max(1) as f64,
        ))
    }

    pub struct SingleInstanceGuard(HANDLE);
    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// Acquires `Local\Orbit.Singleton`. Returns `None` if an existing instance
    /// is running (and notifies it via `WM_COPYDATA` to open its popover).
    pub fn acquire_single_instance(hidden_background: bool) -> Option<SingleInstanceGuard> {
        let name_w = wide_z(SINGLETON_MUTEX);
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(name_w.as_ptr())) }.ok()?;
        let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already {
            let class_w = wide_z("OrbitMainHiddenWindow");
            if let Ok(existing) = unsafe { FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR::null()) }
                && !existing.is_invalid()
                && !hidden_background
            {
                let cds = COPYDATASTRUCT {
                    dwData: COPYDATA_OPEN_TAG,
                    cbData: 0,
                    lpData: std::ptr::null_mut(),
                };
                unsafe {
                    let _ = SendMessageW(
                        existing,
                        WM_COPYDATA,
                        Some(WPARAM(0)),
                        Some(LPARAM(&cds as *const _ as isize)),
                    );
                }
            }
            unsafe {
                let _ = CloseHandle(handle);
            }
            return None;
        }
        Some(SingleInstanceGuard(handle))
    }

    struct ChannelSink {
        tx: Sender<UiEvent>,
        main_hwnd: HWND,
    }
    // SAFETY: Windows HWND is just a window handle id valid to post messages across threads.
    unsafe impl Send for ChannelSink {}
    impl UiSink for ChannelSink {
        fn emit(&mut self, event: UiEvent) {
            let _ = self.tx.send(event);
            unsafe {
                let _ = PostMessageW(
                    Some(self.main_hwnd),
                    WM_SESSION_EVENT,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    struct ActiveSession {
        cmd_tx: Sender<UiCommand>,
        join: Option<std::thread::JoinHandle<()>>,
    }

    impl ActiveSession {
        fn send(&self, cmd: UiCommand) {
            let _ = self.cmd_tx.send(cmd);
        }

        fn close(&mut self) {
            let _ = self.cmd_tx.send(UiCommand::Stop);
            if let Some(h) = self.join.take() {
                let _ = h.join();
            }
        }
    }

    impl Drop for ActiveSession {
        fn drop(&mut self) {
            self.close();
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ConnState {
        Off,
        Connecting,
        Connected,
        Unreachable,
    }

    /// Results of off-UI-thread work (brain start, key test, model reply),
    /// drained on the 20 ms maintenance tick so the window never freezes.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum CheckPurpose {
        ApiTest,
        Connected,
        SavedKey,
    }

    enum AsyncResult {
        BrainReady {
            generation: u64,
            supervisor: BrainSupervisor,
            status: BrainStatus,
        },
        ProviderCheck {
            check: ProviderCheck,
            purpose: CheckPurpose,
        },
    }

    struct AppController {
        main_hwnd: HWND,
        settings: Settings,
        fake_mode: bool,
        tasks: Vec<TaskRecord>,
        memory: MemoryContents,
        tray: Option<TrayIcon>,
        taskbar_created_msg: u32,
        toggle_guard: PopoverToggleGuard,
        popover_win: Option<ChromeWindow>,
        settings_win: Option<ChromeWindow>,
        onboarding_win: Option<ChromeWindow>,
        history_win: Option<ChromeWindow>,
        share_win: Option<ChromeWindow>,
        actions_tx: Sender<String>,
        actions_rx: Receiver<String>,
        ui_events_rx: Receiver<UiEvent>,
        ui_events_tx: Sender<UiEvent>,
        brain: BrainSupervisor,
        session: Option<ActiveSession>,
        brain_session_id: Option<String>,
        conn: ConnState,
        buddy_state: BuddyState,
        buddy_detail: String,
        brain_note: Option<String>,
        answer: Option<String>,
        answer_note: Option<String>,
        pending_confirm: Option<(String, String, u8)>,
        #[allow(dead_code)] // legacy 5-step resume state; first-run uses FirstRunStep
        onboarding_flow: OnboardingFlow,
        esc_tested_in_onboarding: bool,
        capture_check_note: Option<String>,
        practice_note: Option<String>,
        // First-run (3-step) state.
        first_run_step: FirstRunStep,
        perm_checks: PermissionChecks,
        mic_note: Option<String>,
        capture_state: CheckState,
        onboarding_mic: Option<MicCaptureHandle>,
        onboarding_mic_deadline: Option<std::time::Instant>,
        onboarding_mic_got_audio: bool,
        api_checking: bool,
        api_note: Option<String>,
        api_ok: bool,
        connected_checks: ConnectedChecks,
        connected_provider_note: Option<String>,
        connected_model_note: Option<String>,
        connected_started: bool,
        async_tx: Sender<AsyncResult>,
        async_rx: Receiver<AsyncResult>,
        brain_starting: bool,
        brain_restart_pending: bool,
        brain_gen: u64,
        window_error_shown: bool,
        hotkeys: Option<HotkeyController>,
        esc_window_last_t: Option<f64>,
        secure_desktop_active: bool,
        pending_ask: Vec<(String, bool)>,
        voice_local_reported: Option<bool>,
        requested_settings_pane: Option<String>,
        overlay: OverlayController,
        uia_notifier: UiaNotifier,
        app_started: std::time::Instant,
        talk_hold: TalkHold,
        mic_capture: Option<MicCaptureHandle>,
        audio_render: AudioRenderThread,
        tts: TtsEngine,
        uipi_warned: bool,
        draw_ctrl: DrawController,
        arbiter: ExtendedArbiter,
        session_user_events: Arc<Mutex<VecDeque<UserEvent>>>,
        live_active: bool,
        live_detail: Option<String>,
        available_update: Option<freefall_ui_core::settings::update_check::Offer>,
        update_note: Option<String>,
        daily_update_checked: bool,
    }

    impl AppController {
        fn new(main_hwnd: HWND, settings: Settings, fake_mode: bool) -> Self {
            let (actions_tx, actions_rx) = mpsc::channel();
            let (ui_events_tx, ui_events_rx) = mpsc::channel();
            let rec = freefall_ui_core::disclosure::recipients(
                brain_launch::provider(&settings.provider).vendor,
                Some(&settings.model),
                None,
                secrets::has_secret("OPENAI_API_KEY"),
                None,
                settings.voice_local,
            );
            let mut consent = Consent::default();
            if !settings.disclosure_recipients.is_empty() {
                consent.accept(&settings.disclosure_recipients);
            }
            let resume_facts = OnboardingFacts {
                consent_covered: consent.covers(&rec),
                permissions_granted: false,
            };
            let onboarding_flow = OnboardingFlow::resume(
                settings.onboarding_resume_step.as_deref(),
                resume_facts,
            );

            let tasks = std::fs::read_to_string(history_path())
                .ok()
                .and_then(|s| serde_json::from_str::<Vec<TaskRecord>>(&s).ok())
                .unwrap_or_default();

            let mut settings = settings;
            if is_cjk_ime_installed()
                && settings.shortcuts.talk == freefall_ui_core::shortcuts::Shortcut::DEFAULT_TALK
            {
                settings.shortcuts.talk =
                    freefall_ui_core::shortcuts::Shortcut::CJK_DEFAULT_TALK;
            }
            let talk_sc = settings.shortcuts.talk;
            let open_sc = settings
                .shortcuts
                .open
                .unwrap_or(freefall_ui_core::shortcuts::Shortcut::DEFAULT_OPEN);
            let hotkeys = HotkeyController::start(talk_sc, open_sc).ok();
            let _ = HotkeyController::register_raw_input_esc(main_hwnd);

            let overlay = OverlayController::start();
            overlay.send(OverlayCommand::SetVisible(settings.show_buddy));
            overlay.send(OverlayCommand::SetFollowCursor(settings.follow_cursor));
            overlay.send(OverlayCommand::SetSpeed(speed_from_factor(settings.speed)));
            overlay.send(OverlayCommand::SetVisibleToModel(
                settings.let_model_see_freefall,
            ));

            let first_run_step =
                FirstRunStep::from_resume_key(settings.onboarding_resume_step.as_deref());
            let perm_checks = PermissionChecks {
                mic: CheckState::Pending,
                capture: CheckState::Pending,
                share_consent: resume_facts.consent_covered,
                desktop_control: settings.drive_consent,
                esc_tested: false,
            };
            let (async_tx, async_rx) = mpsc::channel();
            let audio_render = AudioRenderThread::start();
            let tts = TtsEngine::start(audio_render.handle.clone());
            let mut draw_ctrl = DrawController::new();
            draw_ctrl.drawing_on = settings.drawing_on;
            let arbiter = ExtendedArbiter::new(pointer_tol_from_setting(settings.pointer_tolerance));
            let session_user_events = Arc::new(Mutex::new(VecDeque::new()));

            Self {
                main_hwnd,
                settings,
                fake_mode,
                tasks,
                memory: MemoryContents::default(),
                tray: None,
                taskbar_created_msg: register_taskbar_created(),
                toggle_guard: PopoverToggleGuard::default(),
                popover_win: None,
                settings_win: None,
                onboarding_win: None,
                history_win: None,
                share_win: None,
                actions_tx,
                actions_rx,
                ui_events_rx,
                ui_events_tx,
                brain: BrainSupervisor::new(),
                session: None,
                brain_session_id: None,
                conn: ConnState::Off,
                buddy_state: BuddyState::Idle,
                buddy_detail: String::new(),
                brain_note: None,
                answer: None,
                answer_note: None,
                pending_confirm: None,
                onboarding_flow,
                esc_tested_in_onboarding: false,
                capture_check_note: None,
                practice_note: None,
                first_run_step,
                perm_checks,
                mic_note: None,
                capture_state: CheckState::Pending,
                onboarding_mic: None,
                onboarding_mic_deadline: None,
                onboarding_mic_got_audio: false,
                api_checking: false,
                api_note: None,
                api_ok: false,
                connected_checks: ConnectedChecks::default(),
                connected_provider_note: None,
                connected_model_note: None,
                connected_started: false,
                async_tx,
                async_rx,
                brain_starting: false,
                brain_restart_pending: false,
                brain_gen: 0,
                window_error_shown: false,
                hotkeys,
                esc_window_last_t: None,
                secure_desktop_active: false,
                pending_ask: Vec::new(),
                voice_local_reported: None,
                requested_settings_pane: None,
                overlay,
                uia_notifier: UiaNotifier::new(),
                app_started: std::time::Instant::now(),
                talk_hold: TalkHold::default(),
                mic_capture: None,
                audio_render,
                tts,
                uipi_warned: false,
                draw_ctrl,
                arbiter,
                session_user_events,
                live_active: false,
                live_detail: None,
                available_update: None,
                update_note: None,
                daily_update_checked: false,
            }
        }

        fn save_history(&self) {
            if let Ok(()) = secrets::ensure_private_dir(&secrets::local_app_dir())
                && let Ok(json) = serde_json::to_string(&self.tasks)
            {
                let _ = std::fs::write(history_path(), json);
            }
        }

        fn consent(&self) -> Consent {
            Consent {
                accepted: (!self.settings.disclosure_recipients.is_empty())
                    .then(|| self.settings.disclosure_recipients.iter().cloned().collect()),
            }
        }

        fn recipients_now(&self) -> Vec<String> {
            let p = brain_launch::provider(&self.settings.provider);
            let voice_local = self.settings.voice_local || !self.settings.speech_model.is_empty();
            disclosure::recipients(
                p.vendor,
                Some(&self.settings.model),
                None,
                secrets::has_secret("OPENAI_API_KEY"),
                None,
                voice_local,
            )
        }

        fn disclosure_accepted(&self) -> bool {
            let rec = self.recipients_now();
            self.consent().covers(&rec)
        }

        fn effective_mode(&self) -> AppMode {
            brain_launch::effective_mode(
                self.settings.mode,
                &self.settings.provider,
                self.settings.drive_consent,
            )
        }

        fn toggle_popover(&mut self) {
            let now = unsafe { GetTickCount64() };
            if !self.toggle_guard.on_toggle_request(now) {
                if let Some(w) = self.popover_win.as_ref() {
                    w.hide();
                }
                return;
            }
            self.open_popover();
        }

        fn open_popover(&mut self) {
            if self.popover_win.is_none() {
                match ChromeWindow::create(
                    ChromeKind::Popover,
                    self.main_hwnd,
                    true,
                    self.settings.let_model_see_freefall,
                    self.actions_tx.clone(),
                ) {
                    Ok(win) => self.popover_win = Some(win),
                    Err(e) => {
                        self.show_window_error(e);
                        return;
                    }
                }
            }
            if let Some(tray) = self.tray.as_ref()
                && let Some(win) = self.popover_win.as_ref()
            {
                let (icon, work, edge) = tray.anchor_geometry();
                let dpi = unsafe { GetDpiForWindow(win.hwnd) }.max(96) as i32;
                let (dw, dh) = ChromeKind::Popover.dip_size();
                let w = (dw * dpi) / 96;
                let h = (dh * dpi) / 96;
                let margin = (8 * dpi) / 96;
                let (x, y) = position_for_tray(icon, work, edge, w, h, margin);
                win.show_at(x, y, w, h);
                self.push_popover_state();
            }
        }

        fn open_chrome_window(&mut self, kind: ChromeKind, pane: Option<String>) {
            self.requested_settings_pane = pane;
            let slot = match kind {
                ChromeKind::Popover => {
                    self.open_popover();
                    return;
                }
                ChromeKind::Settings => &mut self.settings_win,
                ChromeKind::Onboarding => &mut self.onboarding_win,
                ChromeKind::History => &mut self.history_win,
                ChromeKind::Share => &mut self.share_win,
            };
            if slot.is_none() {
                match ChromeWindow::create(
                    kind,
                    self.main_hwnd,
                    true,
                    self.settings.let_model_see_freefall,
                    self.actions_tx.clone(),
                ) {
                    Ok(w) => *slot = Some(w),
                    Err(e) => {
                        // Never fail silently (e.g. WebView2 runtime missing
                        // used to mean: tray icon, no window, no explanation).
                        self.show_window_error(e);
                        return;
                    }
                }
            }
            if let Some(w) = slot.as_ref() {
                if kind == ChromeKind::Onboarding && !self.settings.onboarded {
                    w.show_full();
                } else {
                    w.show_centered();
                }
            }
            if kind == ChromeKind::Onboarding && self.first_run_step == FirstRunStep::Permissions {
                self.start_permission_checks();
            }
            if kind == ChromeKind::Onboarding && self.first_run_step == FirstRunStep::Connected {
                // Resuming on step 3 must run the checks, not sit at Pending.
                self.start_connected_checks();
            }
            self.push_all_views();
        }

        /// Native message box for failures that prevent any window showing.
        fn show_window_error(&mut self, msg: String) {
            self.brain_note = Some(msg.clone());
            if self.window_error_shown {
                return;
            }
            self.window_error_shown = true;
            let text = wide_z(&msg);
            let title = wide_z("Orbit");
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    Some(self.main_hwnd),
                    PCWSTR(text.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    windows::Win32::UI::WindowsAndMessaging::MB_OK
                        | windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
                );
            }
        }

        /// Step 1 live checks: mic consent (registry) + a real short mic
        /// capture probe, and a real local screen-capture grab. Results land
        /// in perm_checks / notes and are pushed to the onboarding window.
        fn start_permission_checks(&mut self) {
            // --- Microphone ---
            self.perm_checks.mic = CheckState::Checking;
            self.mic_note = Some("Checking your microphone…".into());
            match mic_consent_state() {
                MicConsent::Denied => {
                    self.perm_checks.mic = CheckState::Failed;
                    self.mic_note = Some(
                        "Windows is blocking the microphone for desktop apps. Open Microphone settings, turn on microphone access, then press Check again. Typed tasks work without it."
                            .into(),
                    );
                }
                MicConsent::Allowed | MicConsent::Unknown => {
                    if list_capture_devices().is_empty() {
                        self.perm_checks.mic = CheckState::Warn;
                        self.mic_note = Some(
                            "No microphone found. Typed tasks work without it; plug one in and press Check again for voice."
                                .into(),
                        );
                    } else if self.onboarding_mic.is_none() {
                        match MicCaptureHandle::start(self.settings.mic_device_id.clone()) {
                            Ok(h) => {
                                self.onboarding_mic = Some(h);
                                self.onboarding_mic_got_audio = false;
                                self.onboarding_mic_deadline = Some(
                                    std::time::Instant::now()
                                        + std::time::Duration::from_millis(2500),
                                );
                            }
                            Err(e) => {
                                self.perm_checks.mic = CheckState::Failed;
                                self.mic_note = Some(format!(
                                    "Microphone could not be opened: {e}. Check Microphone settings, then press Check again."
                                ));
                            }
                        }
                    }
                }
            }
            // --- Screen capture (local only, nothing sent) ---
            self.run_capture_check();
            self.push_onboarding_state();
        }

        fn run_capture_check(&mut self) {
            self.capture_state = CheckState::Checking;
            let disp = freefall_windows::win::capture::display_under_cursor();
            let result = freefall_windows::win::capture::WinCapture::new(None).and_then(|mut c| {
                let b = c.display_bounds(disp).ok_or("no display bounds")?;
                let plan = freefall_client_core::privacy::plan_capture(
                    &CaptureScope::FullScreen { display: disp },
                    b,
                    &[],
                )
                .map_err(|e| format!("{e:?}"))?;
                freefall_client_core::backend::Capture::grab(&mut c, disp, &plan)
            });
            match result {
                Ok(f) => {
                    self.capture_state = CheckState::Ok;
                    self.capture_check_note = Some(format!(
                        "Screen capture works ({}x{} frame grabbed locally, nothing sent). Windows shows a yellow border around the shared screen while Orbit works; there is no extra Windows prompt to approve.",
                        f.width, f.height
                    ));
                }
                Err(e) => {
                    self.capture_state = CheckState::Failed;
                    self.capture_check_note = Some(format!(
                        "Screen capture failed: {e}. Orbit cannot see your screen until this works; typed answers still work. Press Check again to retry."
                    ));
                }
            }
            self.perm_checks.capture = self.capture_state;
        }

        fn push_all_views(&self) {
            self.push_popover_state();
            self.push_settings_state();
            self.push_onboarding_state();
            self.push_history_state();
            self.push_share_state();
            if let Some(tray) = self.tray.as_ref() {
                // Note: keep updates minimal on steady state; update tooltip with status.
                let _ = tray;
            }
        }

        fn push_popover_state(&self) {
            let Some(win) = self.popover_win.as_ref() else {
                return;
            };
            let offer = model_choice::offer(
                &self.settings.provider,
                chatgpt_plan::SignIn::Unchecked,
                secrets::has_secret,
            )
            .map(|o| {
                json!({
                    "provider": o.provider,
                    "title": o.title,
                    "note": o.note,
                })
            });

            let rec = self.recipients_now();
            let p = brain_launch::provider(&self.settings.provider);
            let working = matches!(
                self.buddy_state,
                BuddyState::Working | BuddyState::Thinking | BuddyState::Waiting
            );
            let cm = if self.settings.capture_mode == CaptureMode::App
                && !self.settings.private_app.is_empty()
            {
                CaptureMode::App
            } else {
                CaptureMode::Screen
            };
            let sending_text = disclosure::menu_bar_title(
                cm,
                self.settings
                    .capture_mode
                    .eq(&CaptureMode::App)
                    .then_some(self.settings.private_app.as_str()),
                &rec,
                working,
            );

            let current_task = task_book::active_index(self.brain_session_id.as_deref(), &self.tasks)
                .map(|i| {
                    let t = &self.tasks[i];
                    let secs = (now_epoch_ms().saturating_sub(t.started_epoch_ms)) / 1000;
                    json!({
                        "title": t.title,
                        "elapsed_text": format!("{}:{:02}", secs / 60, secs % 60),
                        "steps": t.steps.iter().map(|st| json!({
                            "text": st.text,
                            "status": st.status,
                            "duration_text": format!("{:.1} s", st.total_ms() / 1000.0),
                        })).collect::<Vec<_>>(),
                    })
                });

            let recent: Vec<Value> = self
                .tasks
                .iter()
                .filter(|t| t.state != "active")
                .take(3)
                .map(|t| {
                    let dur_s = t
                        .ended_epoch_ms
                        .unwrap_or_else(now_epoch_ms)
                        .saturating_sub(t.started_epoch_ms) as f64
                        / 1000.0;
                    json!({
                        "title": t.title,
                        "landed": t.state == "done",
                        "duration_text": format!("{dur_s:.1} s"),
                        "ago": "now",
                    })
                })
                .collect();

            let pending_confirm = self.pending_confirm.as_ref().map(|(id, summary, rem)| {
                json!({
                    "id": id,
                    "summary": summary,
                    "remaining_s": rem,
                })
            });

            let status_label = match self.conn {
                ConnState::Off => "Not connected",
                ConnState::Connecting => "Starting brain…",
                ConnState::Unreachable => "Not reachable",
                ConnState::Connected => {
                    let w = self.buddy_state.word();
                    if w.is_empty() { "Ready" } else { w }
                }
            };

            let payload = json!({
                "solid": should_use_solid_surface(),
                "connection": match self.conn {
                    ConnState::Off => "off",
                    ConnState::Connecting => "connecting",
                    ConnState::Unreachable => "unreachable",
                    ConnState::Connected => "connected",
                },
                "buddy_state": format!("{:?}", self.buddy_state).to_ascii_lowercase(),
                "status_label": status_label,
                "brain_note": self.brain_note,
                "brain_status": match self.conn {
                    ConnState::Connected => "connected",
                    ConnState::Connecting => "starting",
                    ConnState::Unreachable => "error",
                    ConnState::Off => "off",
                },
                "sending_text": sending_text,
                "model_offer": offer,
                "talk_shortcut": self.settings.shortcuts.talk.display(),
                "listening": self.buddy_state == BuddyState::Listening,
                "shortcut_note": Value::Null,
                "update_note": self.update_note,
                "live": self.live_active,
                "live_enabled": !p.scripted(),
                "live_detail": self.live_detail,
                "mode": self.effective_mode().as_wire(),
                "drive_consent": self.settings.drive_consent,
                "is_demo": p.scripted(),
                "pending_confirm": pending_confirm,
                "answer": self.answer,
                "answer_note": self.answer_note,
                "current_task": current_task,
                "recent": recent,
            });
            win.send_json(&encode_host_message("state", &payload));
        }

        fn push_settings_state(&self) {
            let Some(win) = self.settings_win.as_ref() else {
                return;
            };
            let providers: Vec<Value> = brain_launch::PROVIDERS
                .iter()
                .map(|p| {
                    json!({
                        "name": p.name,
                        "key_hint": p.key_hint,
                        "hidden": false,
                    })
                })
                .collect();
            let key_statuses: Vec<Value> = brain_launch::PROVIDERS
                .iter()
                .filter_map(|p| {
                    p.key_account.map(|acct| {
                        let masked = secrets::masked_suffix(acct);
                        json!({
                            "provider": p.name,
                            "account": acct,
                            "saved": masked.is_some(),
                            "masked": masked,
                        })
                    })
                })
                .collect();
            let languages: Vec<Value> = brain_launch::LANGUAGES
                .iter()
                .map(|&(code, name)| json!({ "code": code, "name": name }))
                .collect();

            let microphones: Vec<Value> = list_capture_devices()
                .into_iter()
                .map(|m| {
                    json!({
                        "id": m.id,
                        "name": m.name,
                        "is_default": m.is_default,
                    })
                })
                .collect();
            let voices: Vec<Value> = list_voices()
                .into_iter()
                .map(|v| {
                    json!({
                        "id": v.id,
                        "name": v.display_name,
                        "language": v.language,
                    })
                })
                .collect();

            let payload = json!({
                "requested_pane": self.requested_settings_pane,
                "settings": self.settings,
                "providers": providers,
                "key_statuses": key_statuses,
                "running_apps": running_app_names(),
                "talk_shortcut": self.settings.shortcuts.talk.display(),
                "open_shortcut": self.settings.shortcuts.open.map(|s| s.display()).unwrap_or_default(),
                "shortcut_note": Value::Null,
                "microphones": microphones,
                "voices": voices,
                "languages": languages,
                "version": crate::diag::APP_VERSION,
            });
            win.send_json(&encode_host_message("settings_data", &payload));
        }

        fn push_onboarding_state(&self) {
            let Some(win) = self.onboarding_win.as_ref() else {
                return;
            };
            let p = brain_launch::provider(&self.settings.provider);
            let rec = self.recipients_now();
            let disc = disclosure::first_run(
                &rec,
                self.settings.voice_local,
                self.settings.memory_enabled,
            );
            let key_saved = p.key_account.is_some_and(secrets::has_secret);
            let key_note = p
                .key_account
                .map(|a| {
                    if let Some(m) = secrets::masked_suffix(a) {
                        format!("Saved in Credential Manager ({m}). Paste a new key to replace it.")
                    } else {
                        p.key_hint.to_string()
                    }
                })
                .unwrap_or_else(|| p.key_hint.to_string());
            let providers: Vec<Value> = brain_launch::PROVIDERS
                .iter()
                .map(|p| json!({ "name": p.name, "hidden": false, "needs_key": p.key_account.is_some(), "default_model": p.default_model }))
                .collect();
            let brain_state = if self.conn == ConnState::Connected {
                CheckState::Ok
            } else if self.brain_starting || self.conn == ConnState::Connecting {
                CheckState::Checking
            } else if self.conn == ConnState::Unreachable {
                CheckState::Failed
            } else {
                self.connected_checks.brain
            };
            let brain_note = match brain_state {
                CheckState::Ok => "Brain is running and connected.".to_string(),
                CheckState::Checking => "Starting the brain…".to_string(),
                CheckState::Failed => self
                    .brain_note
                    .clone()
                    .unwrap_or_else(|| "The brain did not start.".into()),
                _ => "Brain has not started yet.".to_string(),
            };
            let mut connected = self.connected_checks;
            connected.brain = brain_state;
            // Step 2 Continue: key saved (or no-key provider). Testing first
            // is encouraged in copy but a saved key may proceed to Step 3,
            // where provider + model reply are checked for real.
            let api_ready = p.key_account.is_none() || key_saved;
            let can_primary = match self.first_run_step {
                FirstRunStep::Permissions => {
                    self.perm_checks.can_continue()
                        && (self.settings.capture_mode == CaptureMode::Screen
                            || !self.settings.private_app.is_empty())
                }
                FirstRunStep::Api => api_ready && !self.api_checking,
                FirstRunStep::Connected => connected.can_start(),
            };
            let payload = json!({
                "step": self.first_run_step.key(),
                "step_number": self.first_run_step.number(),
                "can_back": self.first_run_step.back().is_some(),
                "can_primary": can_primary,
                "can_start_anyway": self.first_run_step == FirstRunStep::Connected
                    && brain_state == CheckState::Ok,
                "provider": self.settings.provider,
                "model": self.settings.model,
                "providers": providers,
                "needs_key": p.key_account.is_some(),
                "key_saved": key_saved,
                "key_note": key_note,
                "api_checking": self.api_checking,
                "api_note": self.api_note,
                "api_ok": self.api_ok,
                "disclosure_text": disc,
                "capture_mode": self.settings.capture_mode,
                "private_app": self.settings.private_app,
                "running_apps": running_app_names(),
                "mic_state": self.perm_checks.mic.wire(),
                "mic_note": self.mic_note,
                "capture_state": self.capture_state.wire(),
                "capture_check_note": self.capture_check_note,
                "share_consent": self.perm_checks.share_consent,
                "desktop_control": self.perm_checks.desktop_control,
                "esc_tested": self.esc_tested_in_onboarding,
                "drive_ready": self.perm_checks.drive_ready(),
                "connected": {
                    "brain": brain_state.wire(),
                    "brain_note": brain_note,
                    "provider": connected.provider.wire(),
                    "provider_note": self.connected_provider_note,
                    "model_reply": connected.model_reply.wire(),
                    "model_note": self.connected_model_note,
                },
                "talk_shortcut": self.settings.shortcuts.talk.display(),
            });
            win.send_json(&encode_host_message("onboarding_data", &payload));
        }

        fn push_history_state(&self) {
            let Some(win) = self.history_win.as_ref() else {
                return;
            };
            let list: Vec<Value> = self
                .tasks
                .iter()
                .map(|t| {
                    let dur_s = t
                        .ended_epoch_ms
                        .unwrap_or_else(now_epoch_ms)
                        .saturating_sub(t.started_epoch_ms) as f64
                        / 1000.0;
                    json!({
                        "id": t.id,
                        "title": t.title,
                        "state": t.state,
                        "notes": t.notes,
                        "duration_text": format!("{dur_s:.1} s"),
                        "meta": format!("{} · {} actions · {dur_s:.1} s", t.mode, t.steps.len()),
                        "steps": t.steps.iter().map(|s| json!({
                            "line": s.line,
                            "text": s.text,
                            "see": s.see,
                            "send": s.send,
                            "think": s.think,
                            "act": s.act,
                            "app": s.app,
                            "check": s.check,
                            "total_ms": s.total_ms(),
                            "duration_text": format!("{:.1} s", s.total_ms() / 1000.0),
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect();
            win.send_json(&encode_host_message("history_data", &json!({ "tasks": list })));
        }

        fn push_share_state(&self) {
            let Some(win) = self.share_win.as_ref() else {
                return;
            };
            let rec = self.recipients_now();
            let disc = disclosure::first_run(
                &rec,
                self.settings.voice_local,
                self.settings.memory_enabled,
            );
            let payload = json!({
                "disclosure_text": disc,
                "disclosure_new_line": disclosure::new_recipients_line(&self.consent().unaccepted(&rec)),
                "capture_mode": self.settings.capture_mode,
                "private_app": self.settings.private_app,
                "running_apps": running_app_names(),
                "private_hint": disclosure::PRIVATE_MODE_HINT,
                "sending_text": disclosure::menu_bar_title(
                    self.settings.capture_mode,
                    (!self.settings.private_app.is_empty()).then_some(self.settings.private_app.as_str()),
                    &rec,
                    false
                ),
            });
            win.send_json(&encode_host_message("state", &payload));
        }

        /// Starts the brain OFF the UI thread (it can take seconds) with a
        /// visible Starting state; completion arrives via AsyncResult on the
        /// maintenance tick, then `connect_session` opens the WS session.
        fn ensure_session_connected(&mut self) {
            if !self.disclosure_accepted() {
                self.open_chrome_window(ChromeKind::Share, None);
                return;
            }
            if self.session.is_some() || self.brain_starting {
                return;
            }
            self.conn = ConnState::Connecting;
            self.brain_starting = true;
            self.brain_note = Some("Starting brain…".into());
            self.push_popover_state();
            self.push_onboarding_state();

            let cfg = BrainLaunchConfig {
                url: self.settings.brain_url.clone(),
                provider: self.settings.provider.clone(),
                model: self.settings.model.clone(),
                live_provider: self.settings.live_provider.clone(),
                voice_local: self.settings.voice_local,
                voice_language: self.settings.voice_language.clone(),
                speech_model: self.settings.speech_model.clone(),
            };
            let auto_start = self.settings.auto_start_brain;
            self.brain_gen += 1;
            let generation = self.brain_gen;
            let mut supervisor = std::mem::replace(&mut self.brain, BrainSupervisor::new());
            let tx = self.async_tx.clone();
            let spawned = std::thread::Builder::new()
                .name("orbit-brain-start".into())
                .spawn(move || {
                    let status = supervisor.ensure_ready(&cfg, auto_start);
                    let _ = tx.send(AsyncResult::BrainReady {
                        generation,
                        supervisor,
                        status,
                    });
                });
            if spawned.is_err() {
                self.brain_starting = false;
                self.conn = ConnState::Unreachable;
                self.brain_note = Some("Could not start the brain thread. Press Retry.".into());
                self.push_popover_state();
                self.push_onboarding_state();
            }
        }

        fn on_brain_ready(&mut self, generation: u64, supervisor: BrainSupervisor, status: BrainStatus) {
            if generation != self.brain_gen {
                // A restart superseded this start; kill its child rather
                // than adopting a brain launched with stale settings, then
                // run the queued restart with current settings. (Starting
                // the replacement before this one died could adopt the
                // stale brain and then have it killed under us.)
                let mut stale = supervisor;
                stale.stop();
                self.brain_starting = false;
                if self.brain_restart_pending {
                    self.brain_restart_pending = false;
                    self.conn = ConnState::Off;
                    self.ensure_session_connected();
                }
                return;
            }
            self.brain = supervisor;
            self.brain_starting = false;
            match status {
                BrainStatus::Ready { external } => {
                    self.brain_note = external.then(|| {
                        let key_saved = brain_launch::provider(&self.settings.provider)
                            .key_account
                            .is_some_and(secrets::has_secret);
                        brain_launch::external_brain_note(
                            &self.settings.brain_url,
                            &self.settings.provider,
                            key_saved,
                        )
                    });
                    self.connect_session();
                }
                BrainStatus::Failed(reason) => {
                    self.conn = ConnState::Unreachable;
                    self.brain_note = Some(brain_launch::redact(&reason, &[]));
                    self.push_popover_state();
                    self.push_onboarding_state();
                }
                _ => {
                    self.conn = ConnState::Unreachable;
                    self.brain_note = Some("The brain did not start. Press Retry.".into());
                    self.push_popover_state();
                    self.push_onboarding_state();
                }
            }
        }

        fn connect_session(&mut self) {
            if self.session.is_some() {
                return;
            }
            let eff_mode = match self.effective_mode() {
                AppMode::DryRun => Mode::DryRun,
                AppMode::Background => Mode::Background,
                AppMode::Drive => Mode::Drive,
                AppMode::Guide => Mode::Guide,
            };
            // §6.11: Drive requires global hooks installed BEFORE connecting; refuse if unavailable.
            if eff_mode == Mode::Drive && self.hotkeys.is_none() {
                self.conn = ConnState::Unreachable;
                self.brain_note = Some(
                    "Drive mode cannot start because Windows input hooks failed to install."
                        .into(),
                );
                self.push_popover_state();
                return;
            }

            let display = freefall_windows::win::capture::display_under_cursor();
            let scope = if self.settings.capture_mode == CaptureMode::App
                && !self.settings.private_app.is_empty()
            {
                match freefall_windows::win::find_target(&self.settings.private_app) {
                    Ok(binding) => CaptureScope::Private {
                        display,
                        binding,
                        name: self.settings.private_app.clone(),
                    },
                    Err(e) => {
                        self.conn = ConnState::Unreachable;
                        self.brain_note = Some(e);
                        self.push_popover_state();
                        return;
                    }
                }
            } else {
                CaptureScope::FullScreen { display }
            };

            let url = self.settings.brain_url.clone();
            let drive_consent = self.settings.drive_consent;
            let confirm_risky = self.settings.confirm_risky;
            let app_notes_on = self.settings.app_notes_enabled;
            let capture_mode_str = match self.settings.capture_mode {
                CaptureMode::Screen => "screen",
                CaptureMode::App => "app",
            }
            .to_string();
            let fake = self.fake_mode;
            let voice_out_cap = self.settings.voice_on;
            let draw_cap = self.settings.drawing_on;
            let draw_visible_cap = self.settings.drawing_on
                && self.settings.drawings_visible
                && self.settings.let_model_see_freefall;
            let user_queue = self.session_user_events.clone();
            if let Ok(mut q) = user_queue.lock() {
                q.clear();
            }
            let (cmd_tx, cmd_rx) = mpsc::channel::<UiCommand>();
            let sink = ChannelSink {
                tx: self.ui_events_tx.clone(),
                main_hwnd: self.main_hwnd,
            };
            let err_sink = ChannelSink {
                tx: self.ui_events_tx.clone(),
                main_hwnd: self.main_hwnd,
            };

            let join = std::thread::Builder::new()
                .name("freefall-session".into())
                .spawn(move || {
                    run_session_thread(
                        url,
                        eff_mode,
                        scope,
                        drive_consent,
                        confirm_risky,
                        app_notes_on,
                        capture_mode_str,
                        voice_out_cap,
                        draw_cap,
                        draw_visible_cap,
                        fake,
                        user_queue,
                        sink,
                        err_sink,
                        cmd_rx,
                    );
                })
                .ok();
            self.session = Some(ActiveSession { cmd_tx, join });
        }

        fn ask(&mut self, text: String, replay: bool) {
            if text.trim().is_empty() {
                return;
            }
            self.pending_ask.push((text, replay));
            if self.session.is_none() {
                self.ensure_session_connected();
            }
            if self.conn == ConnState::Connected {
                self.flush_pending_asks();
            }
        }

        fn flush_pending_asks(&mut self) {
            if let Some(s) = self.session.as_ref() {
                for (text, replay) in self.pending_ask.drain(..) {
                    s.send(UiCommand::SendText { text, replay });
                }
            }
        }

        fn handle_action(&mut self, action: PageAction) {
            match action {
                PageAction::Ready => self.push_all_views(),
                PageAction::Ask { text, replay } => self.ask(text, replay),
                PageAction::ToggleTalk => {
                    self.brain_note = Some("Hold your talk hotkey or type in Ask (Voice capture lands in P4).".into());
                    self.push_popover_state();
                }
                PageAction::RetryConnect => {
                    if self.brain_starting {
                        return;
                    }
                    if let Some(mut s) = self.session.take() {
                        s.close();
                    }
                    // Respawn our own brain from scratch on Retry so a hung
                    // or stale child cannot keep the app Unreachable. An
                    // external brain (not managed) is left alone; the
                    // stale-provider guard judges it on connect.
                    if self.brain.is_managing_child() {
                        self.brain.stop();
                    }
                    self.conn = ConnState::Off;
                    if self.first_run_step == FirstRunStep::Connected
                        && !self.settings.onboarded
                    {
                        self.start_connected_checks();
                    } else {
                        self.ensure_session_connected();
                    }
                    self.push_all_views();
                }
                PageAction::AcceptModelOffer => {
                    if let Some(o) = model_choice::offer(
                        &self.settings.provider,
                        chatgpt_plan::SignIn::Unchecked,
                        secrets::has_secret,
                    ) {
                        if let Some(prov) = o.provider {
                            let info = brain_launch::provider(&prov);
                            self.settings.provider = info.name.to_string();
                            self.settings.model = info.default_model.to_string();
                            let _ = save_settings(&self.settings);
                            self.restart_brain_and_session();
                            self.push_all_views();
                        } else {
                            self.open_chrome_window(ChromeKind::Settings, Some("models".into()));
                        }
                    }
                }
                PageAction::OpenWindow { window, pane } => match window.as_str() {
                    "settings" => self.open_chrome_window(ChromeKind::Settings, pane),
                    "onboarding" => self.open_chrome_window(ChromeKind::Onboarding, None),
                    "history" => self.open_chrome_window(ChromeKind::History, None),
                    "share" => self.open_chrome_window(ChromeKind::Share, None),
                    _ => self.open_popover(),
                },
                PageAction::SetMode { mode } => {
                    if let Some(m) = AppMode::from_wire(&mode) {
                        self.settings.mode = m;
                        let _ = save_settings(&self.settings);
                        if let Some(mut s) = self.session.take() {
                            s.close();
                            self.conn = ConnState::Off;
                        }
                        self.push_all_views();
                    }
                }
                PageAction::ConfirmReply { id, approved } => {
                    if let Some(s) = self.session.as_ref() {
                        s.send(UiCommand::ConfirmReply { id, approved });
                    }
                    self.pending_confirm = None;
                    self.overlay.send(OverlayCommand::ResolveConfirm);
                    self.push_popover_state();
                }
                PageAction::DismissAnswer => {
                    self.answer = None;
                    self.answer_note = None;
                    self.push_popover_state();
                }
                PageAction::StopTask => {
                    self.audio_render.handle.stop_now();
                    self.tts.stop_now();
                    if let Some(mut mic) = self.mic_capture.take() {
                        mic.stop();
                    }
                    if let Some(s) = self.session.as_ref() {
                        s.send(UiCommand::Stop);
                    }
                }
                PageAction::Quit => {
                    self.audio_render.stop();
                    self.tts.stop();
                    if let Some(mut mic) = self.mic_capture.take() {
                        mic.stop();
                    }
                    if let Some(mut hk) = self.hotkeys.take() {
                        hk.stop();
                    }
                    if let Some(mut s) = self.session.take() {
                        s.close();
                    }
                    self.overlay.stop();
                    self.brain.stop();
                    unsafe { PostQuitMessage(0) };
                }
                PageAction::AcceptDisclosure => {
                    let rec = self.recipients_now();
                    let mut consent = self.consent();
                    consent.accept(&rec);
                    self.settings.disclosure_recipients = consent
                        .accepted
                        .map(|set| set.into_iter().collect())
                        .unwrap_or_default();
                    let _ = save_settings(&self.settings);
                    if let Some(w) = self.share_win.as_ref() {
                        w.hide();
                    }
                    self.ensure_session_connected();
                    self.push_all_views();
                }
                PageAction::SetPrivacy {
                    capture_mode,
                    private_app,
                } => {
                    self.settings.capture_mode = if capture_mode == "app" {
                        CaptureMode::App
                    } else {
                        CaptureMode::Screen
                    };
                    self.settings.private_app = private_app;
                    let _ = save_settings(&self.settings);
                    self.push_all_views();
                }
                PageAction::SaveKey {
                    provider,
                    account,
                    key,
                } => {
                    let p = brain_launch::provider(&provider);
                    if let Some(acct) = account.as_deref().or(p.key_account) {
                        if let Err(e) = secrets::write_secret(acct, &key) {
                            self.brain_note = Some(e);
                        } else {
                            // Real HTTPS check, but off the UI thread with a
                            // hard timeout (was: synchronous, unbounded).
                            let model = self.settings.model.clone();
                            self.spawn_provider_check(
                                provider.clone(),
                                model,
                                Some(key.clone()),
                                CheckPurpose::SavedKey,
                            );
                            if let Some(next_p) = model_choice::provider_after_saving_key(
                                &self.settings.provider,
                                acct,
                            ) {
                                let np = brain_launch::provider(next_p);
                                self.settings.provider = np.name.to_string();
                                self.settings.model = np.default_model.to_string();
                            }
                            let _ = save_settings(&self.settings);
                            self.restart_brain_and_session();
                        }
                        self.push_all_views();
                    }
                }
                PageAction::RemoveKey { account } => {
                    let _ = secrets::delete_secret(&account);
                    self.restart_brain_and_session();
                    self.push_all_views();
                }
                PageAction::UpdateSettings(val) => {
                    self.apply_settings_patch(val);
                    self.push_all_views();
                }
                PageAction::ClearMemory => {
                    self.memory = MemoryContents::default();
                    if let Some(s) = self.session.as_ref() {
                        s.send(UiCommand::SetMemory(String::new()));
                    }
                }
                PageAction::OpenMicSettings => {
                    let uri = wide_z("ms-settings:privacy-microphone");
                    let op = wide_z("open");
                    unsafe {
                        let _ = windows::Win32::UI::Shell::ShellExecuteW(
                            None,
                            PCWSTR(op.as_ptr()),
                            PCWSTR(uri.as_ptr()),
                            PCWSTR::null(),
                            PCWSTR::null(),
                            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
                        );
                    }
                }
                PageAction::TestCapture => {
                    self.run_capture_check();
                    self.push_onboarding_state();
                }
                PageAction::RunOnboardingPractice => {
                    self.practice_note = Some(
                        "Preview: Find Jev in Directory -> Click #2 Search -> Done (0 real clicks)."
                            .into(),
                    );
                    self.push_onboarding_state();
                }
                PageAction::OnboardingAction { action } => {
                    match action.as_str() {
                        "back" => {
                            if let Some(prev) = self.first_run_step.back() {
                                self.first_run_step = prev;
                                self.settings.onboarding_resume_step =
                                    Some(prev.key().to_string());
                                let _ = save_settings(&self.settings);
                                if prev == FirstRunStep::Permissions {
                                    self.start_permission_checks();
                                }
                            }
                        }
                        "primary" | "next" => self.first_run_advance(),
                        "start" => self.first_run_finish(true),
                        _ => {}
                    }
                    self.push_all_views();
                }
                PageAction::SetShareConsent {
                    share,
                    desktop_control,
                } => {
                    self.perm_checks.share_consent = share;
                    self.perm_checks.desktop_control = desktop_control;
                    if share {
                        let rec = self.recipients_now();
                        let mut c = self.consent();
                        c.accept(&rec);
                        self.settings.disclosure_recipients = c
                            .accepted
                            .map(|set| set.into_iter().collect())
                            .unwrap_or_default();
                    } else {
                        self.settings.disclosure_recipients.clear();
                    }
                    self.settings.drive_consent = desktop_control;
                    let _ = save_settings(&self.settings);
                    self.push_onboarding_state();
                }
                PageAction::RecheckPermissions => {
                    self.start_permission_checks();
                    self.push_onboarding_state();
                }
                PageAction::TestConnection {
                    provider,
                    model,
                    key,
                } => {
                    self.test_connection(provider, model, key);
                }
                PageAction::SaveApiSetup {
                    provider,
                    model,
                    key,
                } => {
                    self.save_api_setup(provider, model, key);
                }
                PageAction::ReplayTask { title } => {
                    self.settings.mode = AppMode::DryRun;
                    let _ = save_settings(&self.settings);
                    self.ask(title, true);
                    self.push_all_views();
                }
                PageAction::DeleteHistory { id } => {
                    self.tasks.retain(|t| t.id != id);
                    self.save_history();
                    self.push_all_views();
                }
                PageAction::InsertAnswer => {
                    if let Some(ans) = self.answer.clone()
                        && let Some(s) = self.session.as_ref()
                    {
                        s.send(UiCommand::AnswerInsert(ans));
                    }
                }
                PageAction::SetLive { enabled } => {
                    if !self.disclosure_accepted() {
                        self.open_chrome_window(ChromeKind::Share, None);
                        return;
                    }
                    self.live_active = enabled;
                    if enabled && self.session.is_none() {
                        self.ensure_session_connected();
                    }
                    if let Some(s) = self.session.as_ref() {
                        let start = enabled.then(|| LiveStart {
                            provider: Some(self.settings.live_provider.clone()),
                            speak: Some(self.settings.voice_on),
                        });
                        s.send(UiCommand::SetLive(start));
                    }
                    self.push_popover_state();
                }
                PageAction::CheckUpdates => {
                    use freefall_ui_core::settings::update_check::Outcome;
                    let res = crate::update::check_for_updates(crate::diag::APP_VERSION);
                    self.settings.last_update_check_epoch_s = Some(now_epoch_ms() / 1000);
                    let _ = save_settings(&self.settings);
                    match res {
                        Outcome::Available(offer) => {
                            self.update_note =
                                Some(format!("Orbit {} is ready to download.", offer.version));
                            self.available_update = Some(offer);
                        }
                        Outcome::Downloaded(offer) => {
                            self.update_note =
                                Some(format!("Orbit {} downloaded and verified.", offer.version));
                            self.available_update = Some(offer);
                        }
                        Outcome::UpToDate(v) => {
                            self.update_note = Some(format!("You are up to date (Orbit {v})."));
                            self.available_update = None;
                        }
                        Outcome::NoKey { message, .. }
                        | Outcome::NoBuild(message)
                        | Outcome::Failed { message, .. } => {
                            self.update_note = Some(message);
                        }
                    }
                    self.push_popover_state();
                }
                PageAction::OpenUpdate => {
                    if let Some(offer) = self.available_update.clone() {
                        match crate::update::download_verified_update(&offer, false) {
                            Ok(msi) => {
                                self.update_note =
                                    Some(format!("Installing Orbit {}…", offer.version));
                                self.push_popover_state();
                                if let Err(e) = crate::update::launch_msi_install(&msi) {
                                    self.update_note = Some(e);
                                    self.push_popover_state();
                                } else {
                                    if let Some(mut s) = self.session.take() {
                                        s.close();
                                    }
                                    self.overlay.stop();
                                    self.brain.stop();
                                    unsafe { PostQuitMessage(0) };
                                }
                            }
                            Err(e) => {
                                self.update_note = Some(e);
                                self.push_popover_state();
                            }
                        }
                    }
                }
                PageAction::DismissUpdate => {
                    self.update_note = None;
                    self.push_popover_state();
                }
                _ => {}
            }
        }

        fn apply_settings_patch(&mut self, patch: Value) {
            let Some(obj) = patch.as_object() else {
                return;
            };
            let mut restart_needed = false;
            if let Some(p) = obj.get("provider").and_then(Value::as_str) {
                let info = brain_launch::provider(p);
                self.settings.provider = info.name.to_string();
                if obj.get("reset_default_model").and_then(Value::as_bool) == Some(true) {
                    self.settings.model = info.default_model.to_string();
                }
                restart_needed = true;
            }
            if let Some(m) = obj.get("model").and_then(Value::as_str) {
                self.settings.model = m.to_string();
                restart_needed = true;
            }
            if let Some(v) = obj.get("brain_url").and_then(Value::as_str) {
                self.settings.brain_url = v.to_string();
                restart_needed = true;
            }
            if let Some(b) = obj.get("auto_start_brain").and_then(Value::as_bool) {
                self.settings.auto_start_brain = b;
            }
            if let Some(b) = obj.get("open_at_login").and_then(Value::as_bool) {
                self.settings.open_at_login = b;
                if let Ok(exe) = std::env::current_exe() {
                    let _ = autostart::set_enabled(b, &exe.to_string_lossy());
                }
            }
            if let Some(b) = obj.get("update_daily_check").and_then(Value::as_bool) {
                self.settings.update_daily_check = b;
            }
            if let Some(b) = obj.get("confirm_risky").and_then(Value::as_bool) {
                self.settings.confirm_risky = b;
            }
            if let Some(n) = obj.get("countdown").and_then(Value::as_u64) {
                self.settings.countdown = (n as u8).clamp(1, 10);
            }
            if let Some(b) = obj.get("drive_consent").and_then(Value::as_bool) {
                if b && !self.settings.drive_consent {
                    // §6.11 explicit confirmation dialog before granting Drive consent.
                    let msg = wide_z("Drive uses your real mouse and keyboard. Press Esc twice to stop.");
                    let title = wide_z("Allow Drive mode?");
                    let ans = unsafe {
                        windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                            Some(self.main_hwnd),
                            PCWSTR(msg.as_ptr()),
                            PCWSTR(title.as_ptr()),
                            windows::Win32::UI::WindowsAndMessaging::MB_OKCANCEL
                                | windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
                        )
                    };
                    if ans == windows::Win32::UI::WindowsAndMessaging::IDOK {
                        self.settings.drive_consent = true;
                    }
                } else {
                    self.settings.drive_consent = b;
                }
            }
            if let Some(tol) = obj.get("pointer_tolerance").and_then(Value::as_str) {
                self.settings.pointer_tolerance = match tol {
                    "sensitive" => freefall_ui_core::settings::PointerTolerancePreset::Sensitive,
                    "assistive" => freefall_ui_core::settings::PointerTolerancePreset::Assistive,
                    _ => freefall_ui_core::settings::PointerTolerancePreset::Standard,
                };
                self.arbiter.set_tolerance(
                    pointer_tol_from_setting(self.settings.pointer_tolerance),
                );
            }
            if let Some(b) = obj.get("show_buddy").and_then(Value::as_bool) {
                self.settings.show_buddy = b;
                self.overlay.send(OverlayCommand::SetVisible(b));
            }
            if let Some(b) = obj.get("follow_cursor").and_then(Value::as_bool) {
                self.settings.follow_cursor = b;
                self.overlay.send(OverlayCommand::SetFollowCursor(b));
            }
            if let Some(sp) = obj.get("speed").and_then(Value::as_str) {
                let s = match sp {
                    "slow" => freefall_ui_core::theme::buddy::Speed::Slow,
                    "fast" => freefall_ui_core::theme::buddy::Speed::Fast,
                    _ => freefall_ui_core::theme::buddy::Speed::Normal,
                };
                self.settings.speed = s.factor();
                self.overlay.send(OverlayCommand::SetSpeed(s));
            }
            if let Some(b) = obj.get("drawing_on").and_then(Value::as_bool) {
                self.settings.drawing_on = b;
                self.draw_ctrl.drawing_on = b;
                if !b {
                    if let Some(ev) = self.draw_ctrl.clear() {
                        if let Some(s) = self.session.as_ref() {
                            s.send(UiCommand::DrawEvent(ev));
                        }
                    }
                    self.overlay
                        .send(OverlayCommand::UpdateDrawBoard(self.draw_ctrl.board.clone()));
                }
            }
            if let Some(b) = obj.get("drawings_visible").and_then(Value::as_bool) {
                self.settings.drawings_visible = b;
            }
            if let Some(b) = obj.get("let_model_see_freefall").and_then(Value::as_bool) {
                self.settings.let_model_see_freefall = b;
                self.overlay.send(OverlayCommand::SetVisibleToModel(b));
                for w in [
                    self.popover_win.as_ref(),
                    self.settings_win.as_ref(),
                    self.onboarding_win.as_ref(),
                    self.history_win.as_ref(),
                    self.share_win.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    w.set_visible_to_model(b);
                }
            }
            if let Some(cap) = obj.get("capture_mode").and_then(Value::as_str) {
                self.settings.capture_mode = if cap == "app" {
                    CaptureMode::App
                } else {
                    CaptureMode::Screen
                };
            }
            if let Some(app) = obj.get("private_app").and_then(Value::as_str) {
                self.settings.private_app = app.to_string();
            }
            if let Some(b) = obj.get("memory_enabled").and_then(Value::as_bool) {
                self.settings.memory_enabled = b;
            }
            if let Some(b) = obj.get("voice_local").and_then(Value::as_bool) {
                self.settings.voice_local = b;
                restart_needed = true;
            }
            if let Some(lang) = obj.get("voice_language").and_then(Value::as_str) {
                self.settings.voice_language = lang.to_string();
                restart_needed = true;
            }
            if let Some(b) = obj.get("voice_on").and_then(Value::as_bool) {
                self.settings.voice_on = b;
                if !b {
                    self.audio_render.handle.stop_now();
                    self.tts.stop_now();
                }
            }
            if let Some(eng) = obj.get("voice_engine").and_then(Value::as_str) {
                self.settings.voice_engine = if eng == "openai" {
                    SpeechEngineKind::OpenAi
                } else {
                    SpeechEngineKind::System
                };
            }
            if let Some(vn) = obj.get("voice_name").and_then(Value::as_str) {
                self.settings.voice_name = vn.to_string();
            }
            if let Some(vr) = obj.get("voice_rate").and_then(Value::as_f64) {
                self.settings.voice_rate = vr;
            }
            if let Some(mid) = obj.get("mic_device_id") {
                self.settings.mic_device_id = mid.as_str().filter(|s| !s.is_empty()).map(str::to_string);
            }
            self.settings.clamp_in_place();
            let _ = save_settings(&self.settings);
            if restart_needed {
                self.restart_brain_and_session();
            }
        }

        /// Brain-side connection test (`freefall doctor --check-provider
        /// --json`) off the UI thread, 40 s hard timeout, same env as brain.
        fn spawn_provider_check(
            &mut self,
            provider: String,
            model: String,
            typed_key: Option<String>,
            purpose: CheckPurpose,
        ) {
            let live = self.settings.live_provider.clone();
            let tx = self.async_tx.clone();
            std::thread::spawn(move || {
                let check = crate::brain::run_provider_check(
                    &provider,
                    &model,
                    &live,
                    typed_key.as_deref(),
                    std::time::Duration::from_secs(40),
                );
                let _ = tx.send(AsyncResult::ProviderCheck { check, purpose });
            });
        }

        /// Step 2 "Test connection": real provider HTTPS check off-thread.
        fn test_connection(&mut self, provider: String, model: String, key: String) {
            let info = brain_launch::provider(&provider);
            // Keep settings in step with what is on screen.
            self.settings.provider = info.name.to_string();
            if !model.trim().is_empty() {
                self.settings.model = model.trim().to_string();
            }
            let _ = save_settings(&self.settings);
            // Keyless providers (Demo/Local/ChatGPT) also go through the
            // doctor test: it knows how to judge each of them for real.
            let effective_key = if !key.trim().is_empty() {
                Some(key.trim().to_string())
            } else {
                None // doctor reads the saved key from the brain env
            };
            if info.key_account.is_some()
                && effective_key.is_none()
                && !info.key_account.is_some_and(secrets::has_secret)
            {
                self.api_ok = false;
                self.api_note = Some(format!(
                    "Paste your {} key first, then press Test connection.",
                    info.name
                ));
                self.push_onboarding_state();
                return;
            }
            self.api_checking = true;
            self.api_note = Some(format!("Testing connection to {}…", info.name));
            self.push_onboarding_state();
            let model = self.settings.model.clone();
            self.spawn_provider_check(
                info.name.to_string(),
                model,
                effective_key,
                CheckPurpose::ApiTest,
            );
        }

        /// Step 2 "Save & start brain": save key, switch provider+model,
        /// start the brain immediately (visible Starting -> Connected).
        fn save_api_setup(&mut self, provider: String, model: String, key: String) {
            let info = brain_launch::provider(&provider);
            self.settings.provider = info.name.to_string();
            self.settings.model = if model.trim().is_empty() {
                info.default_model.to_string()
            } else {
                model.trim().to_string()
            };
            if let Some(acct) = info.key_account {
                if !key.trim().is_empty() {
                    if let Err(e) = secrets::write_secret(acct, key.trim()) {
                        self.api_ok = false;
                        self.api_note = Some(e);
                        self.push_onboarding_state();
                        return;
                    }
                } else if !secrets::has_secret(acct) {
                    self.api_ok = false;
                    self.api_note = Some(format!(
                        "Paste your {} key first. {}",
                        info.name, info.key_hint
                    ));
                    self.push_onboarding_state();
                    return;
                }
            }
            // Step 1 consent named the previous provider's recipients; if
            // the user switched provider here, re-accept for the new one
            // (they just chose it) or the brain would never start.
            if !self.settings.disclosure_recipients.is_empty() {
                let rec = self.recipients_now();
                let mut c = self.consent();
                c.accept(&rec);
                self.settings.disclosure_recipients = c
                    .accepted
                    .map(|set| set.into_iter().collect())
                    .unwrap_or_default();
            }
            let _ = save_settings(&self.settings);
            self.api_note = Some("Saved. Starting the brain…".into());
            self.push_onboarding_state();
            // Consent was given in Step 1, so this spawns the brain now
            // instead of waiting for the first Ask.
            self.restart_brain_and_session();
            self.push_all_views();
        }

        fn first_run_advance(&mut self) {
            match self.first_run_step {
                FirstRunStep::Permissions => {
                    if !self.perm_checks.can_continue() {
                        return;
                    }
                    // Re-accept with the current provider's recipients.
                    let rec = self.recipients_now();
                    let mut c = self.consent();
                    c.accept(&rec);
                    self.settings.disclosure_recipients = c
                        .accepted
                        .map(|set| set.into_iter().collect())
                        .unwrap_or_default();
                    self.first_run_step = FirstRunStep::Api;
                }
                FirstRunStep::Api => {
                    self.first_run_step = FirstRunStep::Connected;
                    self.start_connected_checks();
                }
                FirstRunStep::Connected => {
                    self.first_run_finish(false);
                    return;
                }
            }
            self.settings.onboarding_resume_step = Some(self.first_run_step.key().to_string());
            let _ = save_settings(&self.settings);
            self.push_all_views();
        }

        /// Step 3 checklist: brain WS health + provider reachable + a real
        /// model reply, all live. Safe to call repeatedly (Retry).
        fn start_connected_checks(&mut self) {
            self.connected_started = true;
            // Brain: ensure it is starting/connected.
            if self.conn == ConnState::Connected {
                self.connected_checks.brain = CheckState::Ok;
            } else {
                self.connected_checks.brain = CheckState::Checking;
                if self.conn == ConnState::Unreachable {
                    // Retry path: fresh spawn, not the dead supervisor state.
                    self.brain_gen += 1;
                    self.brain.stop();
                    self.conn = ConnState::Off;
                }
                self.ensure_session_connected();
            }
            let info = brain_launch::provider(&self.settings.provider);
            let key = info
                .key_account
                .and_then(|a| secrets::read_secret(a).ok().flatten())
                .unwrap_or_default();
            if info.key_account.is_some() && key.is_empty() {
                self.connected_checks.provider = CheckState::Failed;
                self.connected_provider_note =
                    Some(format!("No {} key saved. Go back and save one.", info.name));
                self.connected_checks.model_reply = CheckState::Failed;
                self.connected_model_note = Some("No key, so the model cannot reply yet.".into());
                self.push_onboarding_state();
                return;
            }
            self.connected_checks.provider = CheckState::Checking;
            self.connected_provider_note = Some(format!("Checking {}…", info.name));
            self.connected_checks.model_reply = CheckState::Checking;
            self.connected_model_note = Some("Asking the model for a one-word reply…".into());
            self.push_onboarding_state();
            // One brain-side doctor run fills both rows (internet/key_valid
            // -> provider, ok/model_reply -> model reply).
            let model = self.settings.model.clone();
            self.spawn_provider_check(
                info.name.to_string(),
                model,
                None,
                CheckPurpose::Connected,
            );
        }

        /// Start button: finish onboarding, open the main popover Drive-ready
        /// when desktop control + Esc test passed, brain already running.
        fn first_run_finish(&mut self, anyway: bool) {
            let brain_ok = self.conn == ConnState::Connected;
            if !brain_ok && !anyway {
                // Primary on Step 3 without a brain = retry the checks.
                self.start_connected_checks();
                self.push_all_views();
                return;
            }
            if !brain_ok && anyway {
                // "Start anyway" still needs a brain to be useful; treat as
                // retry unless connected. (UI only enables it when brain Ok.)
                self.start_connected_checks();
                self.push_all_views();
                return;
            }
            self.settings.onboarded = true;
            self.settings.onboarding_resume_step = None;
            self.settings.drive_consent = self.perm_checks.desktop_control;
            if self.perm_checks.drive_ready() {
                self.settings.mode = AppMode::Drive;
            } else if self.settings.mode == AppMode::Drive {
                self.settings.mode = AppMode::DryRun;
            }
            let _ = save_settings(&self.settings);
            if let Some(mut mic) = self.onboarding_mic.take() {
                mic.stop();
            }
            if let Some(w) = self.onboarding_win.as_ref() {
                w.hide();
            }
            self.open_popover();
            if self.session.is_none() {
                self.ensure_session_connected();
            }
            if self.perm_checks.desktop_control && !self.esc_tested_in_onboarding {
                self.brain_note = Some(
                    "Drive stays locked until the Esc-twice test passes in onboarding. You are in Dry-run for now."
                        .into(),
                );
            }
            self.push_all_views();
        }

        fn process_async_results(&mut self) {
            let drained: Vec<AsyncResult> = self.async_rx.try_iter().collect();
            for res in drained {
                match res {
                    AsyncResult::BrainReady {
                        generation,
                        supervisor,
                        status,
                    } => self.on_brain_ready(generation, supervisor, status),
                    AsyncResult::ProviderCheck { check, purpose } => {
                        // plain_reason verbatim, per the doctor contract.
                        match purpose {
                            CheckPurpose::ApiTest => {
                                self.api_checking = false;
                                self.api_ok = check.ok;
                                self.api_note = Some(check.plain_reason.clone());
                            }
                            CheckPurpose::SavedKey => {
                                self.api_ok = check.ok;
                                self.api_note = Some(check.plain_reason.clone());
                                if self.settings.onboarded {
                                    self.brain_note = Some(check.plain_reason.clone());
                                }
                            }
                            CheckPurpose::Connected => {
                                self.connected_checks.provider = match check.code.as_str() {
                                    "ok" | "empty_reply" => CheckState::Ok,
                                    "no_credits" | "rate_limited" => CheckState::Warn,
                                    _ if check.internet == Some(true)
                                        && check.key_valid == Some(true) =>
                                    {
                                        CheckState::Warn
                                    }
                                    _ => CheckState::Failed,
                                };
                                self.connected_provider_note =
                                    Some(check.plain_reason.clone());
                                self.connected_checks.model_reply = if check.ok {
                                    CheckState::Ok
                                } else if check.code == "empty_reply"
                                    || check.code == "rate_limited"
                                {
                                    CheckState::Warn
                                } else {
                                    CheckState::Failed
                                };
                                self.connected_model_note = Some(match &check.model_reply {
                                    Some(reply) if check.ok => {
                                        format!("Model replied: \u{201c}{reply}\u{201d}")
                                    }
                                    _ => check.plain_reason.clone(),
                                });
                            }
                        }
                        self.push_all_views();
                    }
                }
            }
        }

        fn restart_brain_and_session(&mut self) {
            if self.brain_starting {
                // Queue behind the in-flight start (see on_brain_ready).
                self.brain_gen += 1;
                self.brain_restart_pending = true;
                if let Some(mut sess) = self.session.take() {
                    sess.close();
                }
                self.conn = ConnState::Connecting;
                self.brain_note = Some("Starting brain…".into());
                self.push_popover_state();
                self.push_onboarding_state();
                return;
            }
            let had_session = self.session.is_some();
            if let Some(mut s) = self.session.take() {
                s.close();
                self.conn = ConnState::Off;
            }
            if brain_launch::settings_change(self.brain.is_managing_child(), had_session)
                == brain_launch::SettingsChange::Restart
            {
                self.brain.stop();
            }
            // Actually restart: previously this only stopped, leaving the app
            // Unreachable after saving a key / changing provider until the
            // user manually hit Retry or Ask. Respawn + reconnect now so
            // "save key -> brain alive with the new provider" just works.
            // Only when a session/brain existed or consent is already given,
            // so a settings tweak before onboarding doesn't pop the Share
            // window unprompted.
            if had_session || self.disclosure_accepted() {
                self.ensure_session_connected();
            }
        }

        fn process_ui_events(&mut self) {
            let drained: Vec<UiEvent> = self.ui_events_rx.try_iter().collect();
            for ev in drained {
                match ev {
                    UiEvent::Connected(created) => {
                        // Stale-brain guard: a brain from an earlier run with
                        // a different provider/model must not be adopted —
                        // its key environment is not the one saved in Orbit.
                        let expected =
                            brain_launch::spec(&self.settings.provider, &self.settings.model);
                        if !brain_launch::provider_spec_matches(
                            created.provider.as_deref(),
                            &expected,
                        ) {
                            if let Some(mut sess) = self.session.take() {
                                sess.close();
                            }
                            self.conn = ConnState::Unreachable;
                            self.brain_note = Some(brain_launch::stale_brain_note(
                                created.provider.as_deref().unwrap_or("unknown"),
                                &expected,
                                &self.settings.brain_url,
                            ));
                            self.push_all_views();
                            continue;
                        }
                        self.conn = ConnState::Connected;
                        self.brain_session_id = Some(created.session);
                        self.voice_local_reported = created.voice_local;
                        self.brain_note = None;
                        self.flush_pending_asks();
                    }
                    UiEvent::Disconnected(reason) => {
                        self.conn = ConnState::Off;
                        self.session = None;
                        self.pending_confirm = None;
                        self.overlay.send(OverlayCommand::ResolveConfirm);
                        self.overlay.send(OverlayCommand::SetState {
                            state: BuddyState::Idle,
                            detail: None,
                        });
                        if let Some(r) = reason {
                            self.brain_note = Some(brain_launch::redact(&r, &[]));
                        }
                    }
                    UiEvent::Label { state, detail } => {
                        self.buddy_state = BuddyState::from_label(&state);
                        self.buddy_detail = detail.clone().unwrap_or_default();
                        self.talk_hold.on_brain_label(&state);
                        self.overlay.send(OverlayCommand::SetState {
                            state: self.buddy_state,
                            detail: detail.clone(),
                        });
                        let now_s = self.app_started.elapsed().as_secs_f64();
                        if !state.is_empty() && state != "Idle" {
                            let msg = format!("Orbit is {}", state.to_ascii_lowercase());
                            self.uia_notifier
                                .announce(self.main_hwnd.0 as isize, &msg, now_s, false);
                        }
                    }
                    UiEvent::Say { text } => {
                        self.overlay.send(OverlayCommand::Say {
                            text: text.clone(),
                            is_transcript: false,
                        });
                        if self.settings.voice_on
                            && self.settings.voice_engine == SpeechEngineKind::System
                            && self.talk_hold.phase != TalkPhase::Listening
                        {
                            let v = (!self.settings.voice_name.is_empty())
                                .then_some(self.settings.voice_name.as_str());
                            self.tts.speak(&text, v, self.settings.voice_rate);
                        }
                        self.answer = Some(text);
                    }
                    UiEvent::VoiceOut { pcm16, .. } => {
                        // Never play while holding talk key (§6.6).
                        if self.settings.voice_on
                            && self.settings.voice_engine == SpeechEngineKind::OpenAi
                            && self.talk_hold.phase != TalkPhase::Listening
                        {
                            let samples: Vec<i16> = pcm16
                                .chunks_exact(2)
                                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                                .collect();
                            self.audio_render.handle.push_pcm_24k(&samples, None);
                        }
                    }
                    UiEvent::TaskUpdated(t) => {
                        let task_id = t.task_id.to_string().trim_matches('"').to_string();
                        let notes = t.notes.as_ref().and_then(|v| {
                            v.as_array().map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str().map(str::to_string))
                                    .collect()
                            })
                        });
                        let mode = self.effective_mode().as_wire().to_string();
                        let mut id_counter = now_epoch_ms();
                        task_book::update(
                            &mut self.tasks,
                            TaskUpdate {
                                session: self.brain_session_id.as_deref(),
                                task_id: &task_id,
                                title: &t.title,
                                state: &t.state,
                                notes,
                                mode: &mode,
                                now_ms: now_epoch_ms(),
                            },
                            || {
                                id_counter += 1;
                                format!("t_{id_counter}")
                            },
                        );
                        if t.state == "done" || t.state == "stopped" {
                            self.save_history();
                        }
                    }
                    UiEvent::Commands(cmds) => {
                        for c in cmds.cmds {
                            task_book::record_step(
                                TaskStep {
                                    id: c.cmd_id,
                                    line: c.line.clone(),
                                    text: c.line,
                                    status: StepStatus::Active,
                                    ok: true,
                                    via: String::new(),
                                    see: None,
                                    send: None,
                                    think: None,
                                    act: None,
                                    app: None,
                                    check: None,
                                    waited_ms: None,
                                },
                                self.brain_session_id.as_deref(),
                                &mut self.tasks,
                            );
                        }
                    }
                    UiEvent::CommandResults(res) => {
                        for r in res.results {
                            if let Some((i, j)) = task_book::step_index(
                                &r.cmd_id,
                                self.brain_session_id.as_deref(),
                                &self.tasks,
                            ) {
                                self.tasks[i].steps[j].status = if r.ok {
                                    StepStatus::Done
                                } else {
                                    StepStatus::Failed
                                };
                                self.tasks[i].steps[j].ok = r.ok;
                            }
                        }
                    }
                    UiEvent::Confirm {
                        id,
                        summary,
                        countdown_s,
                        ..
                    } => {
                        let secs = countdown_s.round().max(1.0) as u8;
                        self.pending_confirm = Some((id.clone(), summary.clone(), secs));
                        self.overlay.send(OverlayCommand::AskConfirm {
                            id,
                            summary: summary.clone(),
                            total_s: countdown_s,
                        });
                        let now_s = self.app_started.elapsed().as_secs_f64();
                        let msg = format!("Orbit wants to {} in {} seconds", summary.to_ascii_lowercase(), secs);
                        self.uia_notifier
                            .announce(self.main_hwnd.0 as isize, &msg, now_s, true);
                    }
                    UiEvent::Draw {
                        cmd_id,
                        line,
                        mapping,
                        element,
                    } => {
                        let now_s = self.app_started.elapsed().as_secs_f64();
                        match self.draw_ctrl.handle_command(
                            &cmd_id,
                            &line,
                            mapping,
                            element.as_deref(),
                            now_s,
                            None,
                        ) {
                            DrawOutcome::Updated { trace_points } => {
                                self.overlay.send(OverlayCommand::UpdateDrawBoard(
                                    self.draw_ctrl.board.clone(),
                                ));
                                if let Some((pts, _dur)) = trace_points
                                    && let Some(first) = pts.first()
                                {
                                    self.overlay.send(OverlayCommand::FlyTo {
                                        target: *first,
                                        speed: speed_from_factor(self.settings.speed),
                                    });
                                }
                            }
                            DrawOutcome::Rejected(msg) => {
                                self.brain_note = Some(msg);
                            }
                        }
                    }
                    UiEvent::LiveState(ls) => {
                        self.live_active = ls.on;
                        self.live_detail = ls
                            .error
                            .clone()
                            .or_else(|| ls.on.then(|| ls.provider.clone().unwrap_or_else(|| "live".into())));
                    }
                    UiEvent::LiveTranscript(lt) => {
                        if !lt.text.is_empty() {
                            self.overlay.send(OverlayCommand::Say {
                                text: lt.text,
                                is_transcript: true,
                            });
                        }
                    }
                    UiEvent::LiveActivity(la) => {
                        self.live_detail = Some(if la.active {
                            format!("{} active", la.who)
                        } else if la.interrupted == Some(true) {
                            "interrupted".into()
                        } else {
                            "listening".into()
                        });
                    }
                    UiEvent::Error(err) => {
                        if err.code == "capture" {
                            self.capture_state = CheckState::Failed;
                            self.perm_checks.capture = CheckState::Failed;
                            self.capture_check_note = Some(err.message.clone());
                        }
                        let clean = brain_launch::redact(&err.message, &[]);
                        self.brain_note = Some(clean.clone());
                        self.overlay.send(OverlayCommand::SetState {
                            state: BuddyState::Error,
                            detail: Some(clean),
                        });
                    }
                    _ => {}
                }
            }
            if let Some(tray) = self.tray.as_mut() {
                tray.update(self.buddy_state, "Orbit");
            }
            self.push_all_views();
        }

        fn poll_onboarding_mic(&mut self) {
            if self.onboarding_mic.is_none() {
                return;
            }
            let mut done: Option<(CheckState, String)> = None;
            if let Some(mic) = self.onboarding_mic.as_ref() {
                for ce in mic.drain() {
                    match ce {
                        CaptureAudioEvent::Chunk { .. } => {
                            self.onboarding_mic_got_audio = true;
                        }
                        CaptureAudioEvent::Level(lv) => {
                            if lv > 0.001 {
                                self.onboarding_mic_got_audio = true;
                                done = Some((
                                    CheckState::Ok,
                                    "Microphone works. Hold your talk shortcut to speak to Orbit.".into(),
                                ));
                            }
                        }
                        CaptureAudioEvent::Blocked(msg) => {
                            done = Some(if mic_consent_state() == MicConsent::Denied {
                                (
                                    CheckState::Failed,
                                    "Windows is blocking the microphone for desktop apps. Open Microphone settings, turn on microphone access, then press Check again.".into(),
                                )
                            } else {
                                (
                                    CheckState::Warn,
                                    format!("{msg} No sound was heard during the check (quiet room or muted mic). Say something and press Check again."),
                                )
                            });
                        }
                        CaptureAudioEvent::Error(e) => {
                            done = Some((
                                CheckState::Failed,
                                format!("Microphone error: {e}. Check Microphone settings, then press Check again."),
                            ));
                        }
                    }
                }
            }
            if done.is_none()
                && self
                    .onboarding_mic_deadline
                    .is_some_and(|d| std::time::Instant::now() >= d)
            {
                done = Some(if self.onboarding_mic_got_audio {
                    (
                        CheckState::Ok,
                        "Microphone is open and receiving audio.".into(),
                    )
                } else {
                    (
                        CheckState::Warn,
                        "Microphone opened but no audio arrived. Check it is not muted, then press Check again. Typed tasks work without it.".into(),
                    )
                });
            }
            if let Some((state, note)) = done {
                if let Some(mut mic) = self.onboarding_mic.take() {
                    mic.stop();
                }
                self.onboarding_mic_deadline = None;
                self.perm_checks.mic = state;
                self.mic_note = Some(note);
                self.push_onboarding_state();
            }
        }

        fn process_maintenance_tick(&mut self) {
            // 0. Async brain/key/model results + onboarding mic probe.
            self.process_async_results();
            self.poll_onboarding_mic();
            // 1. Drain overlay actions.
            while let Some(oe) = self.overlay.try_recv() {
                match oe {
                    OverlayEvent::ConfirmReply { id, approved } => {
                        if let Some(s) = self.session.as_ref() {
                            s.send(UiCommand::ConfirmReply { id, approved });
                        }
                        self.pending_confirm = None;
                        self.push_popover_state();
                    }
                    OverlayEvent::Stop => {
                        self.audio_render.handle.stop_now();
                        self.tts.stop_now();
                        if let Some(s) = self.session.as_ref() {
                            s.send(UiCommand::Stop);
                        }
                    }
                    OverlayEvent::DismissDrawing(id) => {
                        if let Some(ev) = self.draw_ctrl.dismiss(&id)
                            && let Some(s) = self.session.as_ref()
                        {
                            s.send(UiCommand::DrawEvent(ev));
                        }
                        self.overlay
                            .send(OverlayCommand::UpdateDrawBoard(self.draw_ctrl.board.clone()));
                    }
                    OverlayEvent::ClearDrawings => {
                        if let Some(ev) = self.draw_ctrl.clear()
                            && let Some(s) = self.session.as_ref()
                        {
                            s.send(UiCommand::DrawEvent(ev));
                        }
                        self.overlay
                            .send(OverlayCommand::UpdateDrawBoard(self.draw_ctrl.board.clone()));
                    }
                    OverlayEvent::Error(e) => {
                        self.brain_note = Some(e);
                        self.push_popover_state();
                    }
                }
            }

            // 2. Drain captured 40 ms audio chunks & RMS meter.
            if let Some(mic) = self.mic_capture.as_ref() {
                let mut latest_lv = None;
                for ce in mic.drain() {
                    match ce {
                        CaptureAudioEvent::Chunk { pcm_le, seq } => {
                            if let Some(s) = self.session.as_ref() {
                                let ts = self.app_started.elapsed().as_secs_f64();
                                s.send(UiCommand::AudioChunk { ts, seq, pcm16: pcm_le });
                            }
                        }
                        CaptureAudioEvent::Level(lv) => latest_lv = Some(lv),
                        CaptureAudioEvent::Blocked(msg) => {
                            self.brain_note = Some(msg.to_string());
                            self.push_popover_state();
                        }
                        CaptureAudioEvent::Error(e) => {
                            self.brain_note = Some(e);
                            self.push_popover_state();
                        }
                    }
                }
                if let Some(lv) = latest_lv {
                    self.overlay.send(OverlayCommand::SetMicLevel(lv));
                }
            }

            // 3. Drain global hotkeys, Esc twice, Talk down/up, Open command box, liveness.
            let hk_events = self
                .hotkeys
                .as_ref()
                .map(HotkeyController::drain)
                .unwrap_or_default();
            for hev in hk_events {
                match hev {
                    HotkeyEvent::TalkDown => {
                        self.audio_render.handle.stop_now();
                        self.tts.stop_now();
                        if self.talk_hold.on_talk_down() == TalkAction::StartMic {
                            if self.session.is_none() && self.disclosure_accepted() {
                                self.ensure_session_connected();
                            }
                            if let Some(s) = self.session.as_ref() {
                                let mut pt = windows::Win32::Foundation::POINT::default();
                                let _ = unsafe {
                                    windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt)
                                };
                                s.send(UiCommand::TalkDown {
                                    pointer: freefall_client_core::protocol::Point {
                                        x: pt.x as f64,
                                        y: pt.y as f64,
                                    },
                                });
                            }
                            self.overlay.send(OverlayCommand::SetState {
                                state: BuddyState::Listening,
                                detail: Some("Listening".into()),
                            });
                            if self.mic_capture.is_none() {
                                match MicCaptureHandle::start(self.settings.mic_device_id.clone()) {
                                    Ok(h) => self.mic_capture = Some(h),
                                    Err(e) => self.brain_note = Some(e),
                                }
                            }
                            self.push_popover_state();
                        }
                    }
                    HotkeyEvent::TalkUp(ptr) => {
                        if let Some(mut mic) = self.mic_capture.take() {
                            mic.stop();
                        }
                        if let TalkAction::FlushAndSendAudioEnd { pointer } =
                            self.talk_hold.on_talk_up(freefall_ui_core::flight::Point::new(ptr.x, ptr.y))
                        {
                            self.overlay.send(OverlayCommand::SetMicLevel(0.0));
                            self.overlay.send(OverlayCommand::SetState {
                                state: BuddyState::Thinking,
                                detail: Some("Thinking".into()),
                            });
                            if let Some(s) = self.session.as_ref() {
                                s.send(UiCommand::AudioEnd);
                                s.send(UiCommand::TalkUp {
                                    pointer: freefall_client_core::protocol::Point {
                                        x: pointer.x,
                                        y: pointer.y,
                                    },
                                });
                            }
                            self.push_popover_state();
                        }
                    }
                    HotkeyEvent::OpenCommandBox => {
                        self.open_popover();
                    }
                    HotkeyEvent::SingleEscape => {
                        self.audio_render.handle.stop_now();
                        self.tts.stop_now();
                        if let Some(mut mic) = self.mic_capture.take() {
                            mic.stop();
                        }
                        if self.talk_hold.on_escape() == TalkAction::DiscardAudio {
                            self.overlay.send(OverlayCommand::SetState {
                                state: BuddyState::Idle,
                                detail: None,
                            });
                        }
                        if let Some((id, _, _)) = self.pending_confirm.take() {
                            if let Some(s) = self.session.as_ref() {
                                s.send(UiCommand::ConfirmReply { id, approved: false });
                            }
                            self.overlay.send(OverlayCommand::ResolveConfirm);
                        }
                        // §6.8: One Esc clears all drawings.
                        if let Some(ev) = self.draw_ctrl.clear() {
                            if let Some(s) = self.session.as_ref() {
                                s.send(UiCommand::DrawEvent(ev));
                            }
                            self.overlay
                                .send(OverlayCommand::UpdateDrawBoard(self.draw_ctrl.board.clone()));
                        }
                        let now_t = self.app_started.elapsed().as_secs_f64();
                        if let Some(prev) = self.esc_window_last_t
                            && (now_t - prev) <= 1.0
                            && !self.esc_tested_in_onboarding
                        {
                            self.esc_tested_in_onboarding = true;
                            self.perm_checks.esc_tested = true;
                            self.push_onboarding_state();
                        }
                        self.esc_window_last_t = Some(now_t);
                        self.push_popover_state();
                    }
                    HotkeyEvent::DoubleEscape => {
                        self.audio_render.handle.stop_now();
                        self.tts.stop_now();
                        if let Some(mut mic) = self.mic_capture.take() {
                            mic.stop();
                        }
                        self.esc_tested_in_onboarding = true;
                        self.perm_checks.esc_tested = true;
                        if let Some(s) = self.session.as_ref() {
                            s.send(UiCommand::Stop);
                        }
                        self.push_all_views();
                    }
                    HotkeyEvent::HookLost(msg) => {
                        self.audio_render.handle.stop_now();
                        self.tts.stop_now();
                        self.brain_note = Some(msg.to_string());
                        if let Some(s) = self.session.as_ref() {
                            s.send(UiCommand::Stop);
                        }
                        self.push_popover_state();
                    }
                    HotkeyEvent::UserActivity(ev) => {
                        if let Ok(mut q) = self.session_user_events.lock() {
                            q.push_back(ev);
                        }
                    }
                    HotkeyEvent::TakeoverInput(ext) => {
                        let is_bg = self.effective_mode() == AppMode::Background;
                        let is_guide = self.effective_mode() == AppMode::Guide;
                        let busy = matches!(self.buddy_state, BuddyState::Working | BuddyState::Thinking);
                        if !is_bg
                            && !is_guide
                            && self.session.is_some()
                            && self.arbiter.observe(ext, busy) == ArbiterDecision::Interrupt
                        {
                            if let Some(s) = self.session.as_ref() {
                                s.send(UiCommand::Stop);
                            }
                            self.brain_note = Some("Interrupted by your input.".into());
                            self.push_popover_state();
                        }
                    }
                }
            }

            if let Some(hk) = self.hotkeys.as_mut()
                && hk.check_liveness() == LivenessAction::FailClosed
            {
                self.brain_note = Some(crate::hotkeys::HOOK_LOST_MESSAGE.into());
                if let Some(s) = self.session.as_ref() {
                    s.send(UiCommand::Stop);
                }
                self.push_popover_state();
            }

            // 3b. 10 Hz element/window following for active drawings.
            let now_s = self.app_started.elapsed().as_secs_f64();
            let fg_rect = current_foreground_rect();
            let move_evs = self.draw_ctrl.poll_following(now_s, |_tgt| fg_rect);
            if !move_evs.is_empty() {
                self.overlay
                    .send(OverlayCommand::UpdateDrawBoard(self.draw_ctrl.board.clone()));
                if let Some(s) = self.session.as_ref() {
                    for me in move_evs {
                        s.send(UiCommand::DrawEvent(me));
                    }
                }
            }

            if !self.daily_update_checked {
                self.daily_update_checked = true;
                let now_s = now_epoch_ms() / 1000;
                if crate::update::should_check_daily(
                    self.settings.update_daily_check,
                    self.settings.last_update_check_epoch_s,
                    now_s,
                ) {
                    if let freefall_ui_core::settings::update_check::Outcome::Available(offer) =
                        crate::update::check_for_updates(crate::diag::APP_VERSION)
                    {
                        self.update_note =
                            Some(format!("Orbit {} is available.", offer.version));
                        self.available_update = Some(offer);
                        self.push_popover_state();
                    }
                    self.settings.last_update_check_epoch_s = Some(now_s);
                    let _ = save_settings(&self.settings);
                }
            }
            // 4. UIPI elevated foreground notice (non-intrusive banner).
            let elev = foreground_is_elevated();
            if elev && !self.uipi_warned {
                self.uipi_warned = true;
                self.brain_note = Some(ELEVATED_FOREGROUND_MESSAGE.into());
                self.push_popover_state();
            } else if !elev {
                self.uipi_warned = false;
            }
            // Check secure desktop (UAC / Ctrl+Alt+Del).
            let sec = power::is_secure_desktop();
            if sec && !self.secure_desktop_active {
                self.secure_desktop_active = true;
                self.brain_note = Some(power::SECURE_DESKTOP_MESSAGE.into());
                if let Some(s) = self.session.as_ref() {
                    s.send(UiCommand::Stop);
                }
                self.push_popover_state();
            } else if !sec && self.secure_desktop_active {
                self.secure_desktop_active = false;
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum MicConsent {
        Allowed,
        Denied,
        Unknown,
    }

    /// Reads the Windows microphone privacy consent for desktop apps:
    /// HKCU CapabilityAccessManager ConsentStore microphone (+ NonPackaged).
    /// "Deny" at either level blocks WASAPI capture for Orbit.
    fn mic_consent_state() -> MicConsent {
        use windows::Win32::System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
        };
        fn read_value(subkey: &str) -> Option<String> {
            let sub = wide_z(subkey);
            let val = wide_z("Value");
            let mut hkey = HKEY::default();
            unsafe {
                if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), Some(0), KEY_READ, &mut hkey)
                    .is_err()
                {
                    return None;
                }
                let mut buf = [0u16; 64];
                let mut sz = (buf.len() * 2) as u32;
                let ok = RegQueryValueExW(
                    hkey,
                    PCWSTR(val.as_ptr()),
                    None,
                    None,
                    Some(buf.as_mut_ptr() as *mut u8),
                    Some(&mut sz),
                )
                .is_ok();
                let _ = RegCloseKey(hkey);
                if !ok {
                    return None;
                }
                let units = (sz as usize / 2).min(buf.len());
                let text = String::from_utf16_lossy(&buf[..units]);
                Some(text.trim_end_matches('\0').trim().to_string())
            }
        }
        let base = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
        let global = read_value(base);
        let desktop = read_value(&format!(r"{base}\NonPackaged"));
        if global.as_deref() == Some("Deny") || desktop.as_deref() == Some("Deny") {
            MicConsent::Denied
        } else if global.as_deref() == Some("Allow") || desktop.as_deref() == Some("Allow") {
            MicConsent::Allowed
        } else {
            MicConsent::Unknown
        }
    }

    fn running_app_names() -> Vec<String> {
        let mut names = std::collections::BTreeSet::new();
        for (_, w) in freefall_windows::win::probe::windows() {
            if let Some(path) = freefall_windows::win::probe::image_path(w.owner.pid)
                && let Some(file) = std::path::Path::new(&path).file_name().and_then(|s| s.to_str())
            {
                let stem = file.strip_suffix(".exe").unwrap_or(file);
                if !stem.eq_ignore_ascii_case("Orbit") && !stem.eq_ignore_ascii_case("Freefall") {
                    names.insert(stem.to_string());
                }
            }
        }
        names.into_iter().collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn run_session_thread(
        url: String,
        mode: Mode,
        scope: CaptureScope,
        drive_consent: bool,
        confirm_risky: bool,
        app_notes_on: bool,
        capture_str: String,
        voice_out_cap: bool,
        draw_cap: bool,
        draw_visible_cap: bool,
        fake: bool,
        user_queue: Arc<Mutex<VecDeque<UserEvent>>>,
        sink: ChannelSink,
        mut err_sink: ChannelSink,
        cmd_rx: Receiver<UiCommand>,
    ) {
        let mut stream_real = (!fake).then(WinCaptureStream::new);
        let mut stream_fake = fake.then(|| fakes::FakeCaptureStream::with_fixture(scope.binding(), 128));

        let backends = if fake {
            fakes::backends(scope.binding()).0
        } else {
            match freefall_windows::win::backends(scope.binding()) {
                Ok(b) => b,
                Err(e) => {
                    let mut s = sink;
                    s.emit(UiEvent::Disconnected(Some(e)));
                    return;
                }
            }
        };

        let transport = match WsTransport::connect(&url, std::time::Duration::from_secs(5)) {
            Ok(t) => t,
            Err(e) => {
                let mut s = sink;
                s.emit(UiEvent::Disconnected(Some(e)));
                return;
            }
        };

        let mut cfg = ClientConfig::new("freefall-windows/0.2");
        cfg.mode = mode;
        cfg.scope = scope.clone();
        cfg.drive_consent = drive_consent;
        cfg.confirm = if confirm_risky {
            ConfirmPolicy::Ask
        } else {
            ConfirmPolicy::Deny
        };
        if voice_out_cap {
            cfg.extra_capabilities.push("voice.out".into());
        }
        cfg.extra_capabilities.push("live".into());
        if draw_cap {
            cfg.extra_capabilities.push("draw".into());
        }
        if draw_visible_cap {
            cfg.extra_capabilities.push("draw.visible".into());
        }
        cfg.capture = Some(capture_str);
        cfg.confirmations = Some(confirm_risky);
        cfg.app_notes = Some(app_notes_on);

        let mut client = Client::new(cfg, transport, backends);
        client.set_ui_sink(Box::new(sink));
        client.set_user_monitor(Box::new(move || {
            user_queue
                .lock()
                .map(|mut q| q.drain(..).collect())
                .unwrap_or_default()
        }));
        if let Err(e) = client.start(std::time::Duration::from_secs(5)) {
            err_sink.emit(UiEvent::Disconnected(Some(format!(
                "Brain session did not start: {e}"
            ))));
            return;
        }

        // Surface capture-start failure in the UI instead of silently
        // streaming zero frames forever (the brain then reports a misleading
        // no-frames error, and the user sees nothing at all).
        let capture_err = if let Some(st) = stream_real.as_mut() {
            freefall_client_core::backend::CaptureStream::start(st, &scope).err()
        } else if let Some(st) = stream_fake.as_mut() {
            freefall_client_core::backend::CaptureStream::start(st, &scope).err()
        } else {
            None
        };
        if let Some(e) = capture_err {
            err_sink.emit(UiEvent::Error(
                freefall_client_core::protocol::ErrorEvent {
                    code: "capture".into(),
                    message: format!(
                        "Screen capture did not start: {e}. Orbit cannot see your screen; check capture in onboarding (Check again) or restart Orbit."
                    ),
                },
            ));
        }

        while !client.stopped() {
            while let Ok(cmd) = cmd_rx.try_recv() {
                let stop = matches!(cmd, UiCommand::Stop);
                if client.handle_ui_command(cmd).is_err() || stop {
                    return;
                }
            }
            if let Some(st) = stream_real.as_mut() {
                let _ = client.poll_stream(st);
            }
            if let Some(st) = stream_fake.as_mut() {
                let _ = client.poll_stream(st);
            }
            if client.pump(std::time::Duration::from_millis(30)).is_err() {
                break;
            }
        }
    }

    pub fn run_app(start_background: bool, fake_mode: bool) -> i32 {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let Some(_guard) = acquire_single_instance(start_background) else {
            return 0;
        };

        let settings = load_settings();
        let hinst = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        let class_w = wide_z("OrbitMainHiddenWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(main_wndproc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            ..Default::default()
        };
        unsafe { RegisterClassW(&wc) };

        let main_hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                PCWSTR(class_w.as_ptr()),
                PCWSTR(wide_z("Orbit").as_ptr()),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(hinst.into()),
                None,
            )
        }
        .unwrap_or_default();

        if main_hwnd.is_invalid() {
            return 1;
        }

        power::register_session_notifications(main_hwnd);
        let state = Rc::new(RefCell::new(AppController::new(
            main_hwnd,
            settings.clone(),
            fake_mode,
        )));
        let raw_ptr = Rc::into_raw(state.clone());
        unsafe {
            SetWindowLongPtrW(main_hwnd, GWLP_USERDATA, raw_ptr as isize);
            let mut tray = TrayIcon::new(main_hwnd);
            tray.add(BuddyState::Idle, "Orbit");
            state.borrow_mut().tray = Some(tray);
            SetTimer(Some(main_hwnd), TIMER_MAINTENANCE_ID, 20, None);
        }

        {
            let mut st = state.borrow_mut();
            if !st.settings.onboarded {
                // First launch: FULL onboarding window immediately, never a
                // hidden tray-only start.
                if !start_background {
                    st.open_chrome_window(ChromeKind::Onboarding, None);
                }
            } else {
                if !start_background {
                    st.open_popover();
                }
                // Brain autostart on launch when onboarded with a key (or a
                // no-key provider): visible Starting -> Connected/error in
                // the popover, with Retry on failure.
                let info = brain_launch::provider(&st.settings.provider);
                let key_ready = info.key_account.is_none_or(secrets::has_secret);
                if key_ready && st.disclosure_accepted() {
                    st.ensure_session_connected();
                } else if !key_ready {
                    st.brain_note = Some(format!(
                        "{} needs an API key. Open Settings > Models to paste one.",
                        info.name
                    ));
                    st.push_popover_state();
                }
            }
        }

        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        loop {
            let r = unsafe { GetMessageW(&mut msg, None, 0, 0).0 };
            if r <= 0 {
                break;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        unsafe {
            let ptr = SetWindowLongPtrW(main_hwnd, GWLP_USERDATA, 0) as *const RefCell<AppController>;
            if !ptr.is_null() {
                drop(Rc::from_raw(ptr));
            }
        }
        0
    }

    unsafe extern "system" fn main_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<AppController>;
            if !ptr.is_null() {
                let state = &*ptr;
                if let Ok(mut st) = state.try_borrow_mut() {
                    if msg == st.taskbar_created_msg && st.taskbar_created_msg != 0 {
                        let bs = st.buddy_state;
                        if let Some(tray) = st.tray.as_mut() {
                            tray.add(bs, "Orbit");
                        }
                        return LRESULT(0);
                    }
                    match msg {
                        WM_TRAY_CALLBACK => {
                            let ev = (lparam.0 & 0xFFFF) as u32;
                            if ev == NIN_SELECT || ev == windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP {
                                st.toggle_popover();
                            } else if ev == WM_RBUTTONUP || ev == windows::Win32::UI::WindowsAndMessaging::WM_CONTEXTMENU {
                                if let Some(cmd) = st.tray.as_ref().and_then(|t| t.show_context_menu()) {
                                    match cmd {
                                        MENU_OPEN => st.open_popover(),
                                        MENU_SETTINGS => st.open_chrome_window(ChromeKind::Settings, None),
                                        MENU_HISTORY => st.open_chrome_window(ChromeKind::History, None),
                                        MENU_UPDATE => st.open_chrome_window(ChromeKind::Settings, Some("about".into())),
                                        MENU_QUIT => {
                                            st.audio_render.stop();
                                            st.tts.stop();
                                            if let Some(mut mic) = st.mic_capture.take() {
                                                mic.stop();
                                            }
                                            if let Some(mut hk) = st.hotkeys.take() {
                                                hk.stop();
                                            }
                                            if let Some(mut s) = st.session.take() {
                                                s.close();
                                            }
                                            st.overlay.stop();
                                            st.brain.stop();
                                            PostQuitMessage(0);
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            return LRESULT(0);
                        }
                        WM_HOST_ACTION => {
                            let pending: Vec<String> = st.actions_rx.try_iter().collect();
                            for raw in pending {
                                if let Ok(act) = parse_message(&raw) {
                                    st.handle_action(act);
                                }
                            }
                            return LRESULT(0);
                        }
                        WM_POPOVER_DEACTIVATED => {
                            let now = GetTickCount64();
                            st.toggle_guard.on_deactivate_close(now);
                            if let Some(w) = st.popover_win.as_ref() {
                                w.hide();
                            }
                            return LRESULT(0);
                        }
                        WM_SESSION_EVENT => {
                            st.process_ui_events();
                            return LRESULT(0);
                        }
                        WM_TIMER if wparam.0 == TIMER_MAINTENANCE_ID => {
                            st.process_maintenance_tick();
                            return LRESULT(0);
                        }
                        WM_INPUT => {
                            if let Some(hk) = st.hotkeys.as_mut() {
                                hk.on_wm_input(HRAWINPUT(lparam.0 as *mut _));
                            }
                            return LRESULT(0);
                        }
                        WM_COPYDATA => {
                            let cds = &*(lparam.0 as *const COPYDATASTRUCT);
                            if cds.dwData == COPYDATA_OPEN_TAG {
                                if st.settings.onboarded {
                                    st.open_popover();
                                } else {
                                    st.open_chrome_window(ChromeKind::Onboarding, None);
                                }
                            }
                            return LRESULT(1);
                        }
                        WM_POWERBROADCAST if wparam.0 as u32 == PBT_APMSUSPEND => {
                            if let Some(s) = st.session.as_ref() {
                                s.send(UiCommand::Stop);
                            }
                        }
                        WM_WTSSESSION_CHANGE if wparam.0 as u32 == WTS_SESSION_LOCK => {
                            if let Some(s) = st.session.as_ref() {
                                s.send(UiCommand::Stop);
                            }
                        }
                        WM_WTSSESSION_CHANGE if wparam.0 as u32 == WTS_SESSION_UNLOCK => {
                            if st.disclosure_accepted() && st.session.is_none() {
                                st.ensure_session_connected();
                            }
                        }
                        WM_DESTROY => {
                            PostQuitMessage(0);
                            return LRESULT(0);
                        }
                        _ => {}
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

#[cfg(windows)]
pub use win_app::run_app;

#[cfg(not(windows))]
pub fn run_app(_start_background: bool, _fake_mode: bool) -> i32 {
    eprintln!("Orbit desktop app runs on Windows only.");
    1
}
