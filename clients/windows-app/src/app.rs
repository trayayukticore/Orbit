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

pub fn resolve_capture_target_gate(
    mode: freefall_ui_core::disclosure::CaptureMode,
    private_app: &str,
) -> Result<Option<&str>, &'static str> {
    match mode {
        freefall_ui_core::disclosure::CaptureMode::Screen => Ok(None),
        freefall_ui_core::disclosure::CaptureMode::App => {
            let trimmed = private_app.trim();
            if trimmed.is_empty() {
                Err("Private mode requires selecting a target application first.")
            } else {
                Ok(Some(trimmed))
            }
        }
    }
}

pub fn should_accept_key_save(
    state: freefall_ui_core::settings::key_check::ApiState,
    http_status: Option<u16>,
    force: bool,
) -> bool {
    use freefall_ui_core::settings::key_check::ApiState;
    match state {
        ApiState::Ready | ApiState::ModelAvailable | ApiState::Authenticated | ApiState::UnsupportedCapability => true,
        ApiState::ModelUnavailable => http_status == Some(200),
        ApiState::Offline | ApiState::NetworkError | ApiState::Timeout => force,
        _ => false,
    }
}

pub fn apply_speed_fields(
    obj: &serde_json::Map<String, serde_json::Value>,
    settings: &mut Settings,
) -> Option<freefall_ui_core::theme::buddy::Speed> {
    use freefall_ui_core::theme::buddy::Speed;
    let mut updated = None;
    if let Some(cs) = obj.get("cursor_speed").and_then(serde_json::Value::as_str) {
        let s = match cs {
            "slow" => Speed::Slow,
            "fast" => Speed::Fast,
            _ => Speed::Normal,
        };
        settings.cursor_speed = s;
        updated = Some(s);
    }
    if let Some(val) = obj.get("speed") {
        if let Some(num) = val.as_f64() {
            settings.speed = num.clamp(0.0, 1.0);
            if obj.get("cursor_speed").is_none() {
                let s = if num < 0.34 {
                    Speed::Slow
                } else if num > 0.67 {
                    Speed::Fast
                } else {
                    Speed::Normal
                };
                settings.cursor_speed = s;
                updated = Some(s);
            }
        } else if let Some(sp) = val.as_str() {
            let s = match sp {
                "slow" => Speed::Slow,
                "fast" => Speed::Fast,
                _ => Speed::Normal,
            };
            settings.cursor_speed = s;
            settings.speed = match s {
                Speed::Slow => 0.2,
                Speed::Normal => 0.5,
                Speed::Fast => 0.9,
            };
            updated = Some(s);
        }
    }
    updated
}

#[cfg(windows)]
mod win_app {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Arc, Mutex};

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
    use freefall_ui_core::onboarding::{OnboardingFacts, OnboardingFlow, OnboardingStep};
    use freefall_ui_core::settings::{
        AppMode, SpeechEngineKind, brain_launch, chatgpt_plan,
        memory::MemoryContents,
        model_choice,
        task_book::{self, StepStatus, TaskRecord, TaskStep, TaskUpdate},
    };
    use freefall_windows::win::capture::WinCaptureStream;
    use serde_json::{Value, json};
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
    };
    use windows::Win32::UI::Input::HRAWINPUT;
    use windows::Win32::UI::Shell::NIN_SELECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GWLP_USERDATA, GetMessageW, GetWindowLongPtrW,
        PBT_APMSUSPEND, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetTimer, SetWindowLongPtrW,
        TranslateMessage, WM_APP, WM_COPYDATA, WM_DESTROY, WM_INPUT, WM_POWERBROADCAST, WM_RBUTTONUP, WM_TIMER,
        WM_WTSSESSION_CHANGE, WNDCLASSW, WS_OVERLAPPEDWINDOW, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };
    use windows::core::PCWSTR;

    use crate::audio::capture::{CaptureAudioEvent, MicCaptureHandle, list_capture_devices};
    use crate::audio::render::AudioRenderThread;
    use crate::audio::tts::{TtsEngine, list_voices};
    use crate::autostart;
    use crate::brain::{BrainLaunchConfig, BrainSupervisor};
    use crate::draw_controller::{DrawController, DrawOutcome};
    use crate::hotkeys::{
        ELEVATED_FOREGROUND_MESSAGE, HotkeyController, HotkeyEvent, LivenessAction, foreground_is_elevated,
        is_cjk_ime_installed,
    };
    use crate::ipc::{PageAction, encode_host_message, parse_message};
    use crate::overlay::{OverlayCommand, OverlayController, OverlayEvent, UiaNotifier};
    use crate::popover::{PopoverToggleGuard, position_for_tray};
    use crate::power;
    use crate::tray::{
        MENU_HISTORY, MENU_OPEN, MENU_QUIT, MENU_SETTINGS, MENU_UPDATE, TrayIcon, WM_TRAY_CALLBACK,
        register_taskbar_created,
    };
    use crate::windows_ui::{
        ChromeKind, ChromeWindow, WM_HOST_ACTION, WM_POPOVER_DEACTIVATED, should_use_solid_surface,
    };

    const WM_SESSION_EVENT: u32 = WM_APP + 30;
    const WM_BG_RESULT: u32 = WM_APP + 31;
    const TIMER_MAINTENANCE_ID: usize = 1;

    fn wide_z(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    fn speed_from_buddy_speed(s: freefall_ui_core::theme::buddy::Speed) -> freefall_ui_core::theme::buddy::Speed {
        s
    }

    fn speed_from_factor(factor: f64) -> freefall_ui_core::theme::buddy::Speed {
        use freefall_ui_core::theme::buddy::Speed;
        if factor <= 0.72 {
            Speed::Slow
        } else if factor >= 1.25 {
            Speed::Fast
        } else {
            Speed::Normal
        }
    }

    fn cursor_point_physical() -> freefall_client_core::protocol::Point {
        let mut pt = windows::Win32::Foundation::POINT::default();
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut pt) };
        freefall_client_core::protocol::Point {
            x: pt.x as f64,
            y: pt.y as f64,
        }
    }

    fn default_diag_for_settings(settings: &Settings) -> freefall_ui_core::settings::key_check::ApiDiagnostic {
        let p = brain_launch::provider(&settings.provider);
        let caps = brain_launch::capabilities(p.name, &settings.model);
        if p.scripted() {
            return freefall_ui_core::settings::key_check::ApiDiagnostic {
                state: freefall_ui_core::settings::key_check::ApiState::Ready,
                title: "Demo mode ready".into(),
                detail: "Offline scripted fixture active; no API key required.".into(),
                recommendation: String::new(),
                http_status: None,
            };
        }
        if matches!(p.vendor, "ollama" | "lmstudio" | "openai-compatible") {
            return freefall_ui_core::settings::key_check::ApiDiagnostic {
                state: freefall_ui_core::settings::key_check::ApiState::NotConfigured,
                title: "Local model endpoint".into(),
                detail: format!(
                    "Click Check connection to verify {} at {}.",
                    p.name, settings.local_endpoint
                ),
                recommendation: if caps.image_understanding {
                    p.key_hint.into()
                } else {
                    "Chosen model may lack vision; test with a vision model such as qwen2.5vl:7b.".into()
                },
                http_status: None,
            };
        }
        if let Some(acct) = p.key_account {
            if let Some(m) = secrets::masked_suffix(acct) {
                return freefall_ui_core::settings::key_check::ApiDiagnostic {
                    state: freefall_ui_core::settings::key_check::ApiState::Authenticated,
                    title: format!("Key stored ({m})"),
                    detail: "Click Check connection to verify live provider & model availability.".into(),
                    recommendation: String::new(),
                    http_status: None,
                };
            }
            return freefall_ui_core::settings::key_check::ApiDiagnostic {
                state: freefall_ui_core::settings::key_check::ApiState::NotConfigured,
                title: "API key not configured".into(),
                detail: format!("No credential saved for {}.", p.name),
                recommendation: p.key_hint.into(),
                http_status: None,
            };
        }
        freefall_ui_core::settings::key_check::ApiDiagnostic {
            state: freefall_ui_core::settings::key_check::ApiState::Authenticated,
            title: format!("{} selected", p.name),
            detail: p.key_hint.into(),
            recommendation: String::new(),
            http_status: None,
        }
    }

    fn pointer_tol_from_setting(p: freefall_ui_core::settings::PointerTolerancePreset) -> PointerTolerance {
        match p {
            freefall_ui_core::settings::PointerTolerancePreset::Sensitive => PointerTolerance::Sensitive,
            freefall_ui_core::settings::PointerTolerancePreset::Assistive => PointerTolerance::Assistive,
            freefall_ui_core::settings::PointerTolerancePreset::Standard => PointerTolerance::Standard,
        }
    }

    fn current_foreground_rect() -> Option<freefall_ui_core::draw::Rect> {
        let mut r = windows::Win32::Foundation::RECT::default();
        unsafe {
            let fg = windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow();
            if fg.is_invalid() || windows::Win32::UI::WindowsAndMessaging::GetWindowRect(fg, &mut r).is_err() {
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
        job_gen: u64,
        tx: Sender<(u64, UiEvent)>,
        main_hwnd: HWND,
    }
    // SAFETY: Windows HWND is just a window handle id valid to post messages across threads.
    unsafe impl Send for ChannelSink {}
    impl UiSink for ChannelSink {
        fn emit(&mut self, event: UiEvent) {
            let _ = self.tx.send((self.job_gen, event));
            unsafe {
                let _ = PostMessageW(Some(self.main_hwnd), WM_SESSION_EVENT, WPARAM(0), LPARAM(0));
            }
        }
    }

    enum BgJob {
        ValidateAndSaveKey {
            job_gen: u64,
            provider: String,
            model: String,
            account: String,
            key: String,
            local_endpoint: String,
            force: bool,
        },
        TestConnection {
            job_gen: u64,
            provider: String,
            model: String,
            key: Option<String>,
            local_endpoint: String,
        },
        ProbeLocalModels {
            job_gen: u64,
            endpoint: String,
            provider: String,
        },
        CheckUpdates {
            job_gen: u64,
        },
        DownloadUpdate {
            job_gen: u64,
            offer: freefall_ui_core::settings::update_check::Offer,
            allow_unsigned: bool,
        },
        WaitBrainReady {
            job_gen: u64,
            url: String,
            log_path: std::path::PathBuf,
            bundled: bool,
            port: u16,
            provider: String,
        },
        Shutdown,
    }

    enum BgResult {
        KeyValidated {
            job_gen: u64,
            provider: String,
            account: String,
            key: String,
            force: bool,
            diag: freefall_ui_core::settings::key_check::ApiDiagnostic,
            models: Vec<String>,
        },
        ConnectionTested {
            job_gen: u64,
            diag: freefall_ui_core::settings::key_check::ApiDiagnostic,
            models: Vec<String>,
        },
        LocalModelsProbed {
            job_gen: u64,
            diag: freefall_ui_core::settings::key_check::ApiDiagnostic,
            models: Vec<String>,
        },
        UpdatesChecked {
            job_gen: u64,
            outcome: freefall_ui_core::settings::update_check::Outcome,
        },
        UpdateDownloaded {
            job_gen: u64,
            version: String,
            res: Result<std::path::PathBuf, String>,
        },
        BrainPollFinished {
            job_gen: u64,
            ready: bool,
            log_path: std::path::PathBuf,
            bundled: bool,
            port: u16,
            provider: String,
        },
    }

    fn spawn_bg_worker(main_hwnd: HWND) -> (Sender<BgJob>, Receiver<BgResult>, Option<std::thread::JoinHandle<()>>) {
        let (job_tx, job_rx) = mpsc::channel::<BgJob>();
        let (res_tx, res_rx) = mpsc::channel::<BgResult>();
        let hwnd_raw = main_hwnd.0 as isize;
        let handle = std::thread::Builder::new()
            .name("orbit-bg".into())
            .spawn(move || {
                let notify = |tx: &Sender<BgResult>, r: BgResult| {
                    let _ = tx.send(r);
                    unsafe {
                        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_BG_RESULT, WPARAM(0), LPARAM(0));
                    }
                };
                while let Ok(job) = job_rx.recv() {
                    match job {
                        BgJob::Shutdown => break,
                        BgJob::ValidateAndSaveKey {
                            job_gen,
                            provider,
                            model,
                            account,
                            key,
                            local_endpoint,
                            force,
                        } => {
                            let (diag, models) =
                                secrets::validate_provider_http(&provider, &model, &key, &local_endpoint);
                            notify(
                                &res_tx,
                                BgResult::KeyValidated {
                                    job_gen,
                                    provider,
                                    account,
                                    key,
                                    force,
                                    diag,
                                    models,
                                },
                            );
                        }
                        BgJob::TestConnection {
                            job_gen,
                            provider,
                            model,
                            key,
                            local_endpoint,
                        } => {
                            let effective_key = key.unwrap_or_else(|| {
                                brain_launch::provider(&provider)
                                    .key_account
                                    .and_then(|a| secrets::read_secret(a).ok().flatten())
                                    .unwrap_or_default()
                            });
                            let (diag, models) =
                                secrets::validate_provider_http(&provider, &model, &effective_key, &local_endpoint);
                            notify(&res_tx, BgResult::ConnectionTested { job_gen, diag, models });
                        }
                        BgJob::ProbeLocalModels {
                            job_gen,
                            endpoint,
                            provider,
                        } => {
                            let (diag, models) = secrets::validate_provider_http(&provider, "", "", &endpoint);
                            notify(&res_tx, BgResult::LocalModelsProbed { job_gen, diag, models });
                        }
                        BgJob::CheckUpdates { job_gen } => {
                            let outcome = crate::update::check_for_updates(crate::diag::APP_VERSION);
                            notify(&res_tx, BgResult::UpdatesChecked { job_gen, outcome });
                        }
                        BgJob::DownloadUpdate {
                            job_gen,
                            offer,
                            allow_unsigned,
                        } => {
                            let version = offer.version.clone();
                            let res = crate::update::download_verified_update(&offer, allow_unsigned);
                            notify(&res_tx, BgResult::UpdateDownloaded { job_gen, version, res });
                        }
                        BgJob::WaitBrainReady {
                            job_gen,
                            url,
                            log_path,
                            bundled,
                            port,
                            provider,
                        } => {
                            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
                            let mut ready = false;
                            while std::time::Instant::now() < deadline {
                                if crate::brain::probe_ws_handshake(&url) {
                                    ready = true;
                                    break;
                                }
                                std::thread::sleep(std::time::Duration::from_millis(100));
                            }
                            notify(
                                &res_tx,
                                BgResult::BrainPollFinished {
                                    job_gen,
                                    ready,
                                    log_path,
                                    bundled,
                                    port,
                                    provider,
                                },
                            );
                        }
                    }
                }
            })
            .ok();
        (job_tx, res_rx, handle)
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
        ui_events_rx: Receiver<(u64, UiEvent)>,
        ui_events_tx: Sender<(u64, UiEvent)>,
        bg_tx: Sender<BgJob>,
        bg_rx: Receiver<BgResult>,
        bg_thread: Option<std::thread::JoinHandle<()>>,
        validation_gen: u64,
        session_gen: u64,
        brain_gen: u64,
        update_gen: u64,
        api_diag: freefall_ui_core::settings::key_check::ApiDiagnostic,
        discovered_models: Vec<String>,
        last_validated_label: Option<String>,
        last_error_diag: Option<String>,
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
        onboarding_flow: OnboardingFlow,
        esc_tested_in_onboarding: bool,
        capture_check_note: Option<String>,
        practice_note: Option<String>,
        hotkeys: Option<HotkeyController>,
        esc_window_last_t: Option<f64>,
        secure_desktop_active: bool,
        pending_ask: Vec<(String, bool)>,
        pending_talk_down: Option<freefall_client_core::protocol::Point>,
        pending_audio: Vec<(f64, u32, Vec<u8>)>,
        pending_talk_up: Option<freefall_client_core::protocol::Point>,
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
            let onboarding_flow = OnboardingFlow::resume(settings.onboarding_resume_step.as_deref(), resume_facts);

            let tasks = std::fs::read_to_string(history_path())
                .ok()
                .and_then(|s| serde_json::from_str::<Vec<TaskRecord>>(&s).ok())
                .unwrap_or_default();

            let mut settings = settings;
            if is_cjk_ime_installed() && settings.shortcuts.talk == freefall_ui_core::shortcuts::Shortcut::DEFAULT_TALK
            {
                settings.shortcuts.talk = freefall_ui_core::shortcuts::Shortcut::CJK_DEFAULT_TALK;
            }
            let talk_sc = settings.shortcuts.talk;
            let open_sc = settings
                .shortcuts
                .open
                .unwrap_or(freefall_ui_core::shortcuts::Shortcut::DEFAULT_OPEN);
            let hotkeys = HotkeyController::start(talk_sc, open_sc).ok();
            let _ = HotkeyController::register_raw_input_esc(main_hwnd);

            let (bg_tx, bg_rx, bg_thread) = spawn_bg_worker(main_hwnd);
            let initial_diag = default_diag_for_settings(&settings);
            let overlay = OverlayController::start();
            overlay.send(OverlayCommand::SetVisible(settings.show_buddy));
            overlay.send(OverlayCommand::SetRobotMode(settings.robot_companion));
            overlay.send(OverlayCommand::SetFollowCursor(settings.follow_cursor));
            overlay.send(OverlayCommand::SetSpeed(speed_from_buddy_speed(settings.cursor_speed)));
            overlay.send(OverlayCommand::SetVisibleToModel(settings.let_model_see_freefall));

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
                bg_tx,
                bg_rx,
                bg_thread,
                validation_gen: 1,
                session_gen: 1,
                brain_gen: 1,
                update_gen: 1,
                api_diag: initial_diag,
                discovered_models: Vec::new(),
                last_validated_label: None,
                last_error_diag: None,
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
                hotkeys,
                esc_window_last_t: None,
                secure_desktop_active: false,
                pending_ask: Vec::new(),
                pending_talk_down: None,
                pending_audio: Vec::new(),
                pending_talk_up: None,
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
            brain_launch::effective_mode(self.settings.mode, &self.settings.provider, self.settings.drive_consent)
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
                        self.brain_note = Some(e);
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
            if slot.is_none()
                && let Ok(w) = ChromeWindow::create(
                    kind,
                    self.main_hwnd,
                    true,
                    self.settings.let_model_see_freefall,
                    self.actions_tx.clone(),
                )
            {
                *slot = Some(w);
            }
            if let Some(w) = slot.as_ref() {
                w.show_centered();
            }
            self.push_all_views();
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
            let sending_text = disclosure::menu_bar_title(
                self.settings.capture_mode,
                (self.settings.capture_mode == CaptureMode::App && !self.settings.private_app.trim().is_empty())
                    .then_some(self.settings.private_app.as_str()),
                &rec,
                working,
            );

            let current_task = task_book::active_index(self.brain_session_id.as_deref(), &self.tasks).map(|i| {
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
                ConnState::Connecting => "Connecting",
                ConnState::Unreachable => "Not reachable",
                ConnState::Connected => {
                    let w = self.buddy_state.word();
                    if w.is_empty() { "Ready" } else { w }
                }
            };

            let stt_note: Option<&'static str> = if !p.scripted()
                && !self.settings.voice_local
                && !secrets::has_secret("OPENAI_API_KEY")
                && !secrets::has_secret("GEMINI_API_KEY")
            {
                Some("Voice transcription needs an OpenAI or Gemini API key, or Local speech in Settings -> Voice.")
            } else {
                None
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
                "stt_note": stt_note,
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
                "capture_mode": self.settings.capture_mode,
                "private_app": self.settings.private_app,
                "drive_consent": self.settings.drive_consent,
                "is_demo": p.scripted(),
                "pending_confirm": pending_confirm,
                "answer": self.answer,
                "answer_note": self.answer_note,
                "current_task": current_task,
                "recent": recent,
                "appearance": self.settings.appearance,
                "provider": self.settings.provider,
                "model": self.settings.model,
                "caps": brain_launch::capabilities(&self.settings.provider, &self.settings.model),
                "api_state": self.api_diag.state.as_str(),
                "api_diag": self.api_diag,
                "splash_ready": self.conn == ConnState::Connected
                    || self.brain.is_managing_child()
                    || p.scripted()
                    || !self.discovered_models.is_empty(),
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
                    let is_active = p.name.eq_ignore_ascii_case(&self.settings.provider);
                    let model_for_caps = if is_active && !self.settings.model.is_empty() {
                        self.settings.model.as_str()
                    } else {
                        p.default_model
                    };
                    json!({
                        "name": p.name,
                        "vendor": p.vendor,
                        "default_model": p.default_model,
                        "key_hint": p.key_hint,
                        "key_account": p.key_account,
                        "caps": brain_launch::capabilities(p.name, model_for_caps),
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

            let wv_ver = crate::webview::runtime_version();
            let diagnostics = json!({
                "version": crate::diag::APP_VERSION,
                "backend_status": match self.conn {
                    ConnState::Off => if self.brain.is_managing_child() { "Running (idle)" } else { "Not started" },
                    ConnState::Connecting => "Connecting…",
                    ConnState::Connected => "Connected",
                    ConnState::Unreachable => "Unreachable",
                },
                "webview2_version": wv_ver.clone().unwrap_or_else(|| "Not detected".into()),
                "webview2_ok": wv_ver.is_some(),
                "mic_count": microphones.len(),
                "mic_ok": !microphones.is_empty(),
                "voices_count": voices.len(),
                "local_endpoint": self.settings.local_endpoint,
                "discovered_models_count": self.discovered_models.len(),
                "active_provider": self.settings.provider,
                "active_model": self.settings.model,
                "active_caps": brain_launch::capabilities(&self.settings.provider, &self.settings.model),
                "api_diag": self.api_diag,
                "last_error": self.last_error_diag.as_ref().or(self.brain_note.as_ref()),
                "capture_check_note": self.capture_check_note,
                "hooks_active": self.hotkeys.is_some(),
            });

            let payload = json!({
                "requested_pane": self.requested_settings_pane,
                "settings": self.settings,
                "providers": providers,
                "key_statuses": key_statuses,
                "api_diag": self.api_diag,
                "discovered_models": self.discovered_models,
                "last_validated": self.last_validated_label,
                "diagnostics": diagnostics,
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
            let disc = disclosure::first_run(&rec, self.settings.voice_local, self.settings.memory_enabled);
            let facts = OnboardingFacts {
                consent_covered: self.consent().covers(&rec),
                permissions_granted: self.esc_tested_in_onboarding,
            };
            let key_note = p
                .key_account
                .map(|a| {
                    if let Some(m) = secrets::masked_suffix(a) {
                        format!("Saved in Credential Manager ({m})")
                    } else {
                        p.key_hint.to_string()
                    }
                })
                .unwrap_or_else(|| p.key_hint.to_string());

            let providers: Vec<Value> = brain_launch::PROVIDERS
                .iter()
                .map(|p| json!({ "name": p.name, "hidden": false }))
                .collect();

            let payload = json!({
                "step": self.onboarding_flow.step.key(),
                "can_back": self.onboarding_flow.step != OnboardingStep::Agent,
                "can_skip": self.onboarding_flow.can_skip(),
                "can_primary": self.onboarding_flow.step != OnboardingStep::Share || self.settings.capture_mode == CaptureMode::Screen || !self.settings.private_app.is_empty(),
                "provider": self.settings.provider,
                "providers": providers,
                "key_note": key_note,
                "disclosure_text": disc,
                "capture_mode": self.settings.capture_mode,
                "private_app": self.settings.private_app,
                "running_apps": running_app_names(),
                "esc_tested": self.esc_tested_in_onboarding,
                "capture_check_note": self.capture_check_note,
                "talk_shortcut": self.settings.shortcuts.talk.display(),
                "voice_on": self.settings.voice_on,
                "drive_consent": self.settings.drive_consent,
                "api_diag": self.api_diag,
                "practice_note": self.practice_note,
                "facts_consent": facts.consent_covered,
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
            let disc = disclosure::first_run(&rec, self.settings.voice_local, self.settings.memory_enabled);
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

        fn close_active_session(&mut self) {
            self.session_gen = self.session_gen.wrapping_add(1);
            if let Some(mut s) = self.session.take() {
                s.close();
            }
            self.clear_pending_talks();
            self.conn = ConnState::Off;
            self.brain_session_id = None;
            self.pending_confirm = None;
            self.overlay.send(OverlayCommand::ResolveConfirm);
        }

        fn confirm_drive_consent_dialog(&self) -> bool {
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
            ans == windows::Win32::UI::WindowsAndMessaging::IDOK
        }

        fn ensure_session_connected(&mut self) {
            if !self.disclosure_accepted() {
                self.open_chrome_window(ChromeKind::Share, None);
                return;
            }
            if self.session.is_some() {
                return;
            }
            if let Err(msg) = resolve_capture_target_gate(self.settings.capture_mode, &self.settings.private_app) {
                self.conn = ConnState::Unreachable;
                self.last_error_diag = Some(msg.into());
                self.brain_note = Some(msg.into());
                self.push_all_views();
                return;
            }
            self.conn = ConnState::Connecting;
            self.brain_note = Some("Starting local brain…".into());
            self.push_popover_state();

            let cfg = BrainLaunchConfig {
                url: self.settings.brain_url.clone(),
                provider: self.settings.provider.clone(),
                model: self.settings.model.clone(),
                local_endpoint: self.settings.local_endpoint.clone(),
                live_provider: self.settings.live_provider.clone(),
                voice_local: self.settings.voice_local,
                voice_language: self.settings.voice_language.clone(),
                speech_model: self.settings.speech_model.clone(),
            };
            match self.brain.begin_start(&cfg, self.settings.auto_start_brain) {
                Ok(None) => {
                    let external = !self.brain.is_managing_child();
                    self.brain_note = external.then(|| {
                        let key_saved = brain_launch::provider(&self.settings.provider)
                            .key_account
                            .is_some_and(secrets::has_secret);
                        brain_launch::external_brain_note(&self.settings.brain_url, &self.settings.provider, key_saved)
                    });
                    self.connect_session_worker();
                }
                Ok(Some((log_path, bundled, port))) => {
                    self.brain_gen = self.brain_gen.wrapping_add(1);
                    let _ = self.bg_tx.send(BgJob::WaitBrainReady {
                        job_gen: self.brain_gen,
                        url: self.settings.brain_url.clone(),
                        log_path,
                        bundled,
                        port,
                        provider: self.settings.provider.clone(),
                    });
                }
                Err(reason) => {
                    let clean = brain_launch::redact(&reason, &[]);
                    self.conn = ConnState::Unreachable;
                    self.last_error_diag = Some(clean.clone());
                    self.brain_note = Some(clean);
                    self.push_all_views();
                }
            }
        }

        fn connect_session_worker(&mut self) {
            if self.session.is_some() {
                return;
            }
            let eff_mode = match self.effective_mode() {
                AppMode::DryRun => Mode::DryRun,
                AppMode::Background => Mode::Background,
                AppMode::Drive => Mode::Drive,
                AppMode::Guide => Mode::Guide,
            };
            // Drive requires global hooks installed BEFORE connecting; refuse if unavailable.
            if eff_mode == Mode::Drive && self.hotkeys.is_none() {
                self.conn = ConnState::Unreachable;
                let msg = "Drive mode cannot start because Windows input hooks failed to install.";
                self.last_error_diag = Some(msg.into());
                self.brain_note = Some(msg.into());
                self.push_all_views();
                return;
            }

            let target = match resolve_capture_target_gate(self.settings.capture_mode, &self.settings.private_app) {
                Ok(t) => t.map(str::to_string),
                Err(msg) => {
                    self.conn = ConnState::Unreachable;
                    self.last_error_diag = Some(msg.into());
                    self.brain_note = Some(msg.into());
                    self.push_all_views();
                    return;
                }
            };

            let display = freefall_windows::win::capture::display_under_cursor();
            let scope = if let Some(app_name) = target {
                match freefall_windows::win::find_target(&app_name) {
                    Ok(binding) => CaptureScope::Private {
                        display,
                        binding,
                        name: app_name,
                    },
                    Err(e) => {
                        self.conn = ConnState::Unreachable;
                        self.last_error_diag = Some(e.clone());
                        self.brain_note = Some(e);
                        self.push_all_views();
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
            let draw_visible_cap =
                self.settings.drawing_on && self.settings.drawings_visible && self.settings.let_model_see_freefall;
            let user_queue = self.session_user_events.clone();
            if let Ok(mut q) = user_queue.lock() {
                q.clear();
            }
            let (cmd_tx, cmd_rx) = mpsc::channel::<UiCommand>();
            self.session_gen = self.session_gen.wrapping_add(1);
            let sink = ChannelSink {
                job_gen: self.session_gen,
                tx: self.ui_events_tx.clone(),
                main_hwnd: self.main_hwnd,
            };

            let join = std::thread::Builder::new()
                .name("orbit-session".into())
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
                        cmd_rx,
                    );
                })
                .ok();
            self.session = Some(ActiveSession { cmd_tx, join });
        }

        fn clear_pending_talks(&mut self) {
            self.pending_talk_down = None;
            self.pending_audio.clear();
            self.pending_talk_up = None;
        }

        fn flush_pending_talks(&mut self) {
            if self.conn != ConnState::Connected {
                return;
            }
            let Some(s) = self.session.as_ref() else {
                return;
            };
            if let Some(pointer) = self.pending_talk_down.take() {
                s.send(UiCommand::TalkDown { pointer });
            }
            for (ts, seq, pcm16) in self.pending_audio.drain(..) {
                s.send(UiCommand::AudioChunk { ts, seq, pcm16 });
            }
            if let Some(pointer) = self.pending_talk_up.take() {
                s.send(UiCommand::TalkUp { pointer });
            }
        }

        fn begin_talk(&mut self) {
            self.audio_render.handle.stop_now();
            self.tts.stop_now();
            if self.talk_hold.on_talk_down() == TalkAction::StartMic {
                if self.session.is_none() && self.disclosure_accepted() {
                    self.ensure_session_connected();
                }
                let ptr = cursor_point_physical();
                if self.conn == ConnState::Connected
                    && let Some(s) = self.session.as_ref()
                {
                    s.send(UiCommand::TalkDown { pointer: ptr });
                } else {
                    self.clear_pending_talks();
                    self.pending_talk_down = Some(ptr);
                }
                self.overlay.send(OverlayCommand::SetState {
                    state: BuddyState::Listening,
                    detail: Some("Listening".into()),
                });
                if self.mic_capture.is_none() {
                    match MicCaptureHandle::start(self.settings.mic_device_id.clone()) {
                        Ok(h) => self.mic_capture = Some(h),
                        Err(e) => {
                            self.last_error_diag = Some(e.clone());
                            self.brain_note = Some(e);
                        }
                    }
                }
                self.push_popover_state();
            }
        }

        fn finish_talk(&mut self, ptr: freefall_client_core::protocol::Point) {
            if let Some(mut mic) = self.mic_capture.take() {
                mic.stop();
            }
            if let TalkAction::FlushAndSendAudioEnd { pointer } = self
                .talk_hold
                .on_talk_up(freefall_ui_core::flight::Point::new(ptr.x, ptr.y))
            {
                self.overlay.send(OverlayCommand::SetMicLevel(0.0));
                self.overlay.send(OverlayCommand::SetState {
                    state: BuddyState::Thinking,
                    detail: Some("Thinking".into()),
                });
                let release_ptr = freefall_client_core::protocol::Point {
                    x: pointer.x,
                    y: pointer.y,
                };
                if self.conn == ConnState::Connected
                    && let Some(s) = self.session.as_ref()
                {
                    s.send(UiCommand::TalkUp { pointer: release_ptr });
                } else {
                    self.pending_talk_up = Some(release_ptr);
                }
                self.push_popover_state();
            }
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
                PageAction::TalkDown => self.begin_talk(),
                PageAction::TalkUp => self.finish_talk(cursor_point_physical()),
                PageAction::ToggleTalk => {
                    if self.talk_hold.phase == TalkPhase::Listening {
                        self.finish_talk(cursor_point_physical());
                    } else {
                        self.begin_talk();
                    }
                }
                PageAction::RetryConnect => {
                    self.close_active_session();
                    self.ensure_session_connected();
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
                        if m == AppMode::Drive && !self.settings.drive_consent {
                            if self.confirm_drive_consent_dialog() {
                                self.settings.drive_consent = true;
                            } else {
                                self.push_all_views();
                                return;
                            }
                        }
                        self.settings.mode = m;
                        let _ = save_settings(&self.settings);
                        self.close_active_session();
                        if self.disclosure_accepted() {
                            self.ensure_session_connected();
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
                    self.clear_pending_talks();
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
                    self.close_active_session();
                    self.overlay.stop();
                    self.brain.stop();
                    let _ = self.bg_tx.send(BgJob::Shutdown);
                    if let Some(h) = self.bg_thread.take() {
                        let _ = h.join();
                    }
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
                    let next_mode = if capture_mode == "app" {
                        CaptureMode::App
                    } else {
                        CaptureMode::Screen
                    };
                    let changed = self.settings.capture_mode != next_mode || self.settings.private_app != private_app;
                    self.settings.capture_mode = next_mode;
                    self.settings.private_app = private_app;
                    let _ = save_settings(&self.settings);
                    if changed {
                        self.close_active_session();
                    }
                    self.push_all_views();
                }
                PageAction::SaveKey {
                    provider,
                    account,
                    key,
                    force,
                } => {
                    let p = brain_launch::provider(&provider);
                    if let Some(acct) = account.as_deref().or(p.key_account) {
                        self.validation_gen = self.validation_gen.wrapping_add(1);
                        let job_gen = self.validation_gen;
                        self.api_diag = freefall_ui_core::settings::key_check::ApiDiagnostic {
                            state: freefall_ui_core::settings::key_check::ApiState::Checking,
                            title: format!("Verifying {}…", p.name),
                            detail: "Testing credentials and model availability in the background.".into(),
                            recommendation: String::new(),
                            http_status: None,
                        };
                        let _ = self.bg_tx.send(BgJob::ValidateAndSaveKey {
                            job_gen,
                            provider: p.name.to_string(),
                            model: if self.settings.provider.eq_ignore_ascii_case(p.name) {
                                self.settings.model.clone()
                            } else {
                                p.default_model.to_string()
                            },
                            account: acct.to_string(),
                            key,
                            local_endpoint: self.settings.local_endpoint.clone(),
                            force,
                        });
                        self.push_all_views();
                    }
                }
                PageAction::TestConnection {
                    provider,
                    model,
                    key,
                    local_endpoint,
                } => {
                    let prov_name = if provider.trim().is_empty() {
                        self.settings.provider.clone()
                    } else {
                        brain_launch::provider(&provider).name.to_string()
                    };
                    let eff_model = model
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| self.settings.model.clone());
                    let eff_endpoint = local_endpoint
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| self.settings.local_endpoint.clone());
                    self.validation_gen = self.validation_gen.wrapping_add(1);
                    let job_gen = self.validation_gen;
                    self.api_diag = freefall_ui_core::settings::key_check::ApiDiagnostic {
                        state: freefall_ui_core::settings::key_check::ApiState::Checking,
                        title: format!("Checking {prov_name}…"),
                        detail: "Probing authentication and model availability…".into(),
                        recommendation: String::new(),
                        http_status: None,
                    };
                    let _ = self.bg_tx.send(BgJob::TestConnection {
                        job_gen,
                        provider: prov_name,
                        model: eff_model,
                        key,
                        local_endpoint: eff_endpoint,
                    });
                    self.push_all_views();
                }
                PageAction::ProbeLocalModels { endpoint, backend } => {
                    let prov_name = match backend.as_deref().unwrap_or(self.settings.local_backend.as_str()) {
                        "lmstudio" => "LM Studio",
                        "openai-compatible" => "Local OpenAI-Compatible",
                        _ => "Local (Ollama)",
                    };
                    self.validation_gen = self.validation_gen.wrapping_add(1);
                    let job_gen = self.validation_gen;
                    self.api_diag = freefall_ui_core::settings::key_check::ApiDiagnostic {
                        state: freefall_ui_core::settings::key_check::ApiState::Checking,
                        title: format!("Scanning {endpoint}…"),
                        detail: "Checking installed local models…".into(),
                        recommendation: String::new(),
                        http_status: None,
                    };
                    let _ = self.bg_tx.send(BgJob::ProbeLocalModels {
                        job_gen,
                        endpoint,
                        provider: prov_name.into(),
                    });
                    self.push_all_views();
                }
                PageAction::RefreshDiagnostics => {
                    self.push_all_views();
                }
                PageAction::ClearHistory => {
                    self.tasks.clear();
                    self.save_history();
                    self.push_all_views();
                }
                PageAction::RemoveKey { account } => {
                    let _ = secrets::delete_secret(&account);
                    self.validation_gen = self.validation_gen.wrapping_add(1);
                    self.api_diag = default_diag_for_settings(&self.settings);
                    self.last_validated_label = None;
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
                    let disp = freefall_windows::win::capture::display_under_cursor();
                    let note = match freefall_windows::win::capture::WinCapture::new(None).and_then(|mut c| {
                        let b = c.display_bounds(disp).ok_or("no bounds")?;
                        let plan = freefall_client_core::privacy::plan_capture(
                            &CaptureScope::FullScreen { display: disp },
                            b,
                            &[],
                        )
                        .map_err(|e| format!("{e:?}"))?;
                        freefall_client_core::backend::Capture::grab(&mut c, disp, &plan)
                    }) {
                        Ok(f) => format!("Captured {}x{} local frame ({} B).", f.width, f.height, f.jpeg.len()),
                        Err(e) => format!("Capture failed: {e}"),
                    };
                    self.capture_check_note = Some(note);
                    self.push_onboarding_state();
                    self.push_settings_state();
                }
                PageAction::RunOnboardingPractice => {
                    let disp = freefall_windows::win::capture::display_under_cursor();
                    let cap_status = match freefall_windows::win::capture::WinCapture::new(None).and_then(|mut c| {
                        let b = c.display_bounds(disp).ok_or("no bounds")?;
                        let plan = freefall_client_core::privacy::plan_capture(
                            &CaptureScope::FullScreen { display: disp },
                            b,
                            &[],
                        )
                        .map_err(|e| format!("{e:?}"))?;
                        freefall_client_core::backend::Capture::grab(&mut c, disp, &plan)
                    }) {
                        Ok(f) => format!("Screen capture OK ({}x{})", f.width, f.height),
                        Err(e) => format!("Capture unavailable ({e})"),
                    };
                    let py_status = std::env::current_exe()
                        .ok()
                        .and_then(|p| p.parent().and_then(crate::brain::find_python_for_app))
                        .map(|plan| {
                            if plan.bundled {
                                "Bundled Python brain runtime ready".to_string()
                            } else {
                                format!("Python runtime ready ({})", plan.python.display())
                            }
                        })
                        .unwrap_or_else(|| "Python runtime missing — reinstall or set FREEFALL_PYTHON".to_string());
                    self.practice_note = Some(format!("{cap_status} · {py_status}"));
                    self.push_onboarding_state();
                }
                PageAction::OnboardingAction { action } => {
                    let rec = self.recipients_now();
                    let facts = OnboardingFacts {
                        consent_covered: self.consent().covers(&rec),
                        permissions_granted: self.esc_tested_in_onboarding,
                    };
                    match action.as_str() {
                        "back" => {
                            let _ = self.onboarding_flow.back();
                        }
                        "skip" => {
                            let _ = self.onboarding_flow.skip(facts);
                        }
                        "primary" => {
                            if self.onboarding_flow.step == OnboardingStep::Share {
                                let mut c = self.consent();
                                c.accept(&rec);
                                self.settings.disclosure_recipients =
                                    c.accepted.map(|s| s.into_iter().collect()).unwrap_or_default();
                            }
                            let _ = self.onboarding_flow.next(facts);
                            if self.onboarding_flow.finished {
                                self.settings.onboarded = true;
                                self.settings.onboarding_resume_step = None;
                                if let Some(w) = self.onboarding_win.as_ref() {
                                    w.hide();
                                }
                            } else {
                                self.settings.onboarding_resume_step =
                                    Some(self.onboarding_flow.step.key().to_string());
                            }
                            let _ = save_settings(&self.settings);
                            if self.onboarding_flow.finished {
                                self.open_popover();
                                if self.disclosure_accepted() {
                                    self.ensure_session_connected();
                                }
                            }
                        }
                        _ => {}
                    }
                    self.push_all_views();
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
                    self.update_gen = self.update_gen.wrapping_add(1);
                    let job_gen = self.update_gen;
                    self.update_note = Some("Checking for updates…".into());
                    let _ = self.bg_tx.send(BgJob::CheckUpdates { job_gen });
                    self.push_popover_state();
                }
                PageAction::OpenUpdate => {
                    if let Some(offer) = self.available_update.clone() {
                        self.update_gen = self.update_gen.wrapping_add(1);
                        let job_gen = self.update_gen;
                        self.update_note = Some(format!("Downloading & verifying Orbit {}…", offer.version));
                        let _ = self.bg_tx.send(BgJob::DownloadUpdate {
                            job_gen,
                            offer,
                            allow_unsigned: false,
                        });
                        self.push_popover_state();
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
            let mut session_dispose = false;
            if let Some(p) = obj.get("provider").and_then(Value::as_str) {
                let info = brain_launch::provider(p);
                self.settings.provider = info.name.to_string();
                if obj.get("reset_default_model").and_then(Value::as_bool) == Some(true) {
                    self.settings.model = info.default_model.to_string();
                }
                self.validation_gen = self.validation_gen.wrapping_add(1);
                self.discovered_models.clear();
                self.last_validated_label = None;
                self.api_diag = default_diag_for_settings(&self.settings);
                restart_needed = true;
            }
            if let Some(m) = obj.get("model").and_then(Value::as_str) {
                if self.settings.model != m {
                    self.settings.model = m.to_string();
                    self.validation_gen = self.validation_gen.wrapping_add(1);
                    self.api_diag = default_diag_for_settings(&self.settings);
                    restart_needed = true;
                }
            }
            if let Some(ep) = obj.get("local_endpoint").and_then(Value::as_str) {
                if self.settings.local_endpoint != ep {
                    self.settings.local_endpoint = ep.to_string();
                    self.validation_gen = self.validation_gen.wrapping_add(1);
                    self.discovered_models.clear();
                    restart_needed = true;
                }
            }
            if let Some(lb) = obj.get("local_backend").and_then(Value::as_str) {
                self.settings.local_backend = lb.to_string();
            }
            if let Some(app) = obj.get("appearance").and_then(Value::as_str) {
                self.settings.appearance = match app {
                    "light" => freefall_ui_core::settings::ThemeAppearance::Light,
                    "system" => freefall_ui_core::settings::ThemeAppearance::System,
                    _ => freefall_ui_core::settings::ThemeAppearance::Dark,
                };
            }
            if let Some(b) = obj.get("robot_companion").and_then(Value::as_bool) {
                self.settings.robot_companion = b;
                self.overlay.send(OverlayCommand::SetRobotMode(b));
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
                if self.settings.confirm_risky != b {
                    session_dispose = true;
                }
                self.settings.confirm_risky = b;
            }
            if let Some(n) = obj.get("countdown").and_then(Value::as_u64) {
                self.settings.countdown = (n as u8).clamp(1, 10);
            }
            if let Some(b) = obj.get("drive_consent").and_then(Value::as_bool) {
                let prev = self.settings.drive_consent;
                if b && !self.settings.drive_consent {
                    // Explicit confirmation dialog before granting Drive consent.
                    if self.confirm_drive_consent_dialog() {
                        self.settings.drive_consent = true;
                    }
                } else {
                    self.settings.drive_consent = b;
                }
                if prev != self.settings.drive_consent {
                    session_dispose = true;
                }
            }
            if let Some(tol) = obj.get("pointer_tolerance").and_then(Value::as_str) {
                self.settings.pointer_tolerance = match tol {
                    "sensitive" => freefall_ui_core::settings::PointerTolerancePreset::Sensitive,
                    "assistive" => freefall_ui_core::settings::PointerTolerancePreset::Assistive,
                    _ => freefall_ui_core::settings::PointerTolerancePreset::Standard,
                };
                self.arbiter
                    .set_tolerance(pointer_tol_from_setting(self.settings.pointer_tolerance));
            }
            if let Some(b) = obj.get("show_buddy").and_then(Value::as_bool) {
                self.settings.show_buddy = b;
                self.overlay.send(OverlayCommand::SetVisible(b));
            }
            if let Some(b) = obj.get("follow_cursor").and_then(Value::as_bool) {
                self.settings.follow_cursor = b;
                self.overlay.send(OverlayCommand::SetFollowCursor(b));
            }
            if let Some(s) = apply_speed_fields(obj, &mut self.settings) {
                self.overlay.send(OverlayCommand::SetSpeed(s));
            }
            if let Some(b) = obj.get("drawing_on").and_then(Value::as_bool) {
                if self.settings.drawing_on != b {
                    session_dispose = true;
                }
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
                if self.settings.drawings_visible != b {
                    session_dispose = true;
                }
                self.settings.drawings_visible = b;
            }
            if let Some(b) = obj
                .get("let_model_see_freefall")
                .or_else(|| obj.get("let_model_see_orbit"))
                .and_then(Value::as_bool)
            {
                if self.settings.let_model_see_freefall != b {
                    session_dispose = true;
                }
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
                let next_cap = if cap == "app" {
                    CaptureMode::App
                } else {
                    CaptureMode::Screen
                };
                if self.settings.capture_mode != next_cap {
                    session_dispose = true;
                }
                self.settings.capture_mode = next_cap;
            }
            if let Some(app) = obj.get("private_app").and_then(Value::as_str) {
                if self.settings.private_app != app {
                    session_dispose = true;
                }
                self.settings.private_app = app.to_string();
            }
            if let Some(b) = obj.get("memory_enabled").and_then(Value::as_bool) {
                if self.settings.memory_enabled != b {
                    session_dispose = true;
                }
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
                if self.settings.voice_on != b {
                    session_dispose = true;
                }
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
            } else if session_dispose {
                self.close_active_session();
            }
        }

        fn restart_brain_and_session(&mut self) {
            let had_session = self.session.is_some();
            self.close_active_session();
            self.brain_gen = self.brain_gen.wrapping_add(1);
            if brain_launch::settings_change(self.brain.is_managing_child(), had_session)
                == brain_launch::SettingsChange::Restart
            {
                self.brain.stop();
            }
        }

        fn process_bg_results(&mut self) {
            let drained: Vec<BgResult> = self.bg_rx.try_iter().collect();
            for res in drained {
                match res {
                    BgResult::KeyValidated {
                        job_gen,
                        provider,
                        account,
                        key,
                        force,
                        diag,
                        models,
                    } => {
                        if job_gen != self.validation_gen {
                            continue;
                        }
                        self.api_diag = diag.clone();
                        if !models.is_empty() {
                            self.discovered_models = models.clone();
                        }
                        if should_accept_key_save(diag.state, diag.http_status, force) {
                            match secrets::write_secret(&account, &key) {
                                Ok(()) => {
                                    self.last_validated_label = Some(diag.title.clone());
                                    if let Some(next_p) =
                                        model_choice::provider_after_saving_key(&self.settings.provider, &account)
                                    {
                                        let np = brain_launch::provider(next_p);
                                        self.settings.provider = np.name.to_string();
                                        self.settings.model = brain_launch::pick_best_model(
                                            np.name,
                                            np.default_model,
                                            &self.discovered_models,
                                        )
                                        .unwrap_or_else(|| np.default_model.to_string());
                                    } else if !provider.is_empty() {
                                        let np = brain_launch::provider(&provider);
                                        self.settings.provider = np.name.to_string();
                                        if let Some(best) = brain_launch::pick_best_model(
                                            np.name,
                                            &self.settings.model,
                                            &self.discovered_models,
                                        ) {
                                            self.settings.model = best;
                                        }
                                    }
                                    if diag.state == freefall_ui_core::settings::key_check::ApiState::ModelUnavailable
                                        && diag.http_status == Some(200)
                                        && !self.discovered_models.is_empty()
                                    {
                                        self.api_diag = freefall_ui_core::settings::key_check::ApiDiagnostic {
                                            state: freefall_ui_core::settings::key_check::ApiState::Ready,
                                            title: format!("Connected ({})", self.settings.model),
                                            detail: "API key verified and active model selected automatically.".into(),
                                            recommendation: String::new(),
                                            http_status: diag.http_status,
                                        };
                                        self.last_validated_label = Some(self.api_diag.title.clone());
                                    }
                                    let _ = save_settings(&self.settings);
                                    self.brain_note = None;
                                    self.restart_brain_and_session();
                                }
                                Err(e) => {
                                    self.last_error_diag = Some(e.clone());
                                    self.brain_note = Some(e);
                                }
                            }
                        } else {
                            let err_msg = if diag.recommendation.is_empty() {
                                format!("{}: {}", diag.title, diag.detail)
                            } else {
                                format!("{}: {} ({})", diag.title, diag.detail, diag.recommendation)
                            };
                            self.last_error_diag = Some(err_msg.clone());
                            self.brain_note = Some(err_msg);
                        }
                        self.push_all_views();
                    }
                    BgResult::ConnectionTested { job_gen, diag, models }
                    | BgResult::LocalModelsProbed { job_gen, diag, models } => {
                        if job_gen != self.validation_gen {
                            continue;
                        }
                        self.api_diag = diag.clone();
                        if !models.is_empty() {
                            self.discovered_models = models;
                        }
                        if matches!(
                            diag.state,
                            freefall_ui_core::settings::key_check::ApiState::Ready
                                | freefall_ui_core::settings::key_check::ApiState::ModelAvailable
                                | freefall_ui_core::settings::key_check::ApiState::Authenticated
                        ) {
                            self.last_validated_label = Some(diag.title.clone());
                            self.last_error_diag = None;
                        } else {
                            self.last_error_diag = Some(format!("{}: {}", diag.title, diag.detail));
                        }
                        self.push_all_views();
                    }
                    BgResult::UpdatesChecked { job_gen, outcome } => {
                        if job_gen != self.update_gen {
                            continue;
                        }
                        use freefall_ui_core::settings::update_check::Outcome;
                        self.settings.last_update_check_epoch_s = Some(now_epoch_ms() / 1000);
                        let _ = save_settings(&self.settings);
                        match outcome {
                            Outcome::Available(offer) => {
                                self.update_note = Some(format!("Orbit {} is ready to download.", offer.version));
                                self.available_update = Some(offer);
                            }
                            Outcome::Downloaded(offer) => {
                                self.update_note = Some(format!("Orbit {} downloaded and verified.", offer.version));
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
                    BgResult::UpdateDownloaded { job_gen, version, res } => {
                        if job_gen != self.update_gen {
                            continue;
                        }
                        match res {
                            Ok(msi) => {
                                self.update_note = Some(format!("Installing Orbit {version}…"));
                                self.push_popover_state();
                                if let Err(e) = crate::update::launch_msi_install(&msi) {
                                    self.last_error_diag = Some(e.clone());
                                    self.update_note = Some(e);
                                    self.push_popover_state();
                                } else {
                                    self.close_active_session();
                                    self.overlay.stop();
                                    self.brain.stop();
                                    let _ = self.bg_tx.send(BgJob::Shutdown);
                                    unsafe { PostQuitMessage(0) };
                                }
                            }
                            Err(e) => {
                                self.last_error_diag = Some(e.clone());
                                self.update_note = Some(e);
                                self.push_popover_state();
                            }
                        }
                    }
                    BgResult::BrainPollFinished {
                        job_gen,
                        ready,
                        log_path,
                        bundled,
                        port,
                        provider,
                    } => {
                        if job_gen != self.brain_gen {
                            continue;
                        }
                        if ready {
                            self.brain.mark_ready_child();
                            self.brain_note = None;
                            self.connect_session_worker();
                        } else {
                            let reason = self.brain.explain_timeout_or_exit(&log_path, bundled, port, &provider);
                            let clean = brain_launch::redact(&reason, &[]);
                            self.conn = ConnState::Unreachable;
                            self.last_error_diag = Some(clean.clone());
                            self.brain_note = Some(clean);
                            self.brain.stop();
                            self.push_all_views();
                        }
                    }
                }
            }
        }

        fn process_ui_events(&mut self) {
            let drained: Vec<(u64, UiEvent)> = self.ui_events_rx.try_iter().collect();
            for (ev_gen, ev) in drained {
                if ev_gen != self.session_gen {
                    continue;
                }
                match ev {
                    UiEvent::Connected(created) => {
                        self.conn = ConnState::Connected;
                        self.brain_session_id = Some(created.session);
                        self.voice_local_reported = created.voice_local;
                        self.brain_note = None;
                        self.flush_pending_talks();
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
                            let v = (!self.settings.voice_name.is_empty()).then_some(self.settings.voice_name.as_str());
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
                            v.as_array()
                                .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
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
                            if let Some((i, j)) =
                                task_book::step_index(&r.cmd_id, self.brain_session_id.as_deref(), &self.tasks)
                            {
                                self.tasks[i].steps[j].status =
                                    if r.ok { StepStatus::Done } else { StepStatus::Failed };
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
                        self.uia_notifier.announce(self.main_hwnd.0 as isize, &msg, now_s, true);
                    }
                    UiEvent::Draw {
                        cmd_id,
                        line,
                        mapping,
                        element,
                    } => {
                        let now_s = self.app_started.elapsed().as_secs_f64();
                        match self
                            .draw_ctrl
                            .handle_command(&cmd_id, &line, mapping, element.as_deref(), now_s, None)
                        {
                            DrawOutcome::Updated { trace_points } => {
                                self.overlay
                                    .send(OverlayCommand::UpdateDrawBoard(self.draw_ctrl.board.clone()));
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
                        let clean = brain_launch::redact(&err.message, &[]);
                        self.brain_note = Some(clean.clone());
                        self.overlay.send(OverlayCommand::SetState {
                            state: BuddyState::Error,
                            detail: Some(clean),
                        });
                    }
                    UiEvent::FlyTarget { x, y } => {
                        self.overlay.send(OverlayCommand::FlyTo {
                            target: freefall_ui_core::flight::Point::new(x, y),
                            speed: speed_from_factor(self.settings.speed),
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

        fn process_maintenance_tick(&mut self) {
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
                            let ts = self.app_started.elapsed().as_secs_f64();
                            if self.conn == ConnState::Connected
                                && let Some(s) = self.session.as_ref()
                            {
                                s.send(UiCommand::AudioChunk { ts, seq, pcm16: pcm_le });
                            } else if self.pending_audio.len() < 750 {
                                self.pending_audio.push((ts, seq, pcm_le));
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
            let hk_events = self.hotkeys.as_ref().map(HotkeyController::drain).unwrap_or_default();
            for hev in hk_events {
                match hev {
                    HotkeyEvent::TalkDown => self.begin_talk(),
                    HotkeyEvent::TalkUp(ptr) => self.finish_talk(ptr),
                    HotkeyEvent::OpenCommandBox => {
                        self.open_popover();
                    }
                    HotkeyEvent::SingleEscape => {
                        self.audio_render.handle.stop_now();
                        self.tts.stop_now();
                        self.clear_pending_talks();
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
                            self.push_onboarding_state();
                        }
                        self.esc_window_last_t = Some(now_t);
                        self.push_popover_state();
                    }
                    HotkeyEvent::DoubleEscape => {
                        self.audio_render.handle.stop_now();
                        self.tts.stop_now();
                        self.clear_pending_talks();
                        if let Some(mut mic) = self.mic_capture.take() {
                            mic.stop();
                        }
                        self.esc_tested_in_onboarding = true;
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
                    self.update_gen = self.update_gen.wrapping_add(1);
                    let _ = self.bg_tx.send(BgJob::CheckUpdates {
                        job_gen: self.update_gen,
                    });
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

    struct SessionComGuard(bool);
    impl Drop for SessionComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: balances successful CoInitializeEx on this session worker thread.
                unsafe { CoUninitialize() };
            }
        }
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
        cmd_rx: Receiver<UiCommand>,
    ) {
        let mut _com_guard = SessionComGuard(false);
        if !fake {
            match freefall_windows::win::init() {
                Ok(()) => _com_guard.0 = true,
                Err(e) => {
                    let mut s = sink;
                    s.emit(UiEvent::Disconnected(Some(e)));
                    return;
                }
            }
        }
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

        let mut cfg = ClientConfig::new("orbit-windows/0.3.0");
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
            user_queue.lock().map(|mut q| q.drain(..).collect()).unwrap_or_default()
        }));
        if let Err(e) = client.start(std::time::Duration::from_secs(5)) {
            client.log.push(e.clone());
            client.report_disconnected(e);
            return;
        }

        if let Some(st) = stream_real.as_mut() {
            let _ = freefall_client_core::backend::CaptureStream::start(st, &scope);
        }
        if let Some(st) = stream_fake.as_mut() {
            let _ = freefall_client_core::backend::CaptureStream::start(st, &scope);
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
        let state = Rc::new(RefCell::new(AppController::new(main_hwnd, settings.clone(), fake_mode)));
        let raw_ptr = Rc::into_raw(state.clone());
        unsafe {
            SetWindowLongPtrW(main_hwnd, GWLP_USERDATA, raw_ptr as isize);
            let mut tray = TrayIcon::new(main_hwnd);
            tray.add(BuddyState::Idle, "Orbit");
            state.borrow_mut().tray = Some(tray);
            SetTimer(Some(main_hwnd), TIMER_MAINTENANCE_ID, 20, None);
        }

        if !start_background {
            let mut st = state.borrow_mut();
            if !st.settings.onboarded {
                st.open_chrome_window(ChromeKind::Onboarding, None);
            } else {
                if st.disclosure_accepted() {
                    st.ensure_session_connected();
                }
                st.open_popover();
            }
        } else {
            let mut st = state.borrow_mut();
            if st.settings.onboarded && st.disclosure_accepted() {
                st.ensure_session_connected();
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

    unsafe extern "system" fn main_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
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
                            } else if ev == WM_RBUTTONUP
                                || ev == windows::Win32::UI::WindowsAndMessaging::WM_CONTEXTMENU
                            {
                                if let Some(cmd) = st.tray.as_ref().and_then(|t| t.show_context_menu()) {
                                    match cmd {
                                        MENU_OPEN => st.open_popover(),
                                        MENU_SETTINGS => st.open_chrome_window(ChromeKind::Settings, None),
                                        MENU_HISTORY => st.open_chrome_window(ChromeKind::History, None),
                                        MENU_UPDATE => {
                                            st.open_chrome_window(ChromeKind::Settings, Some("about".into()))
                                        }
                                        MENU_QUIT => {
                                            st.audio_render.stop();
                                            st.tts.stop();
                                            if let Some(mut mic) = st.mic_capture.take() {
                                                mic.stop();
                                            }
                                            if let Some(mut hk) = st.hotkeys.take() {
                                                hk.stop();
                                            }
                                            st.close_active_session();
                                            st.overlay.stop();
                                            st.brain.stop();
                                            let _ = st.bg_tx.send(BgJob::Shutdown);
                                            if let Some(h) = st.bg_thread.take() {
                                                let _ = h.join();
                                            }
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
                        WM_BG_RESULT => {
                            st.process_bg_results();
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
                                st.open_popover();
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

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_ui_core::disclosure::CaptureMode;
    use freefall_ui_core::settings::key_check::ApiState;
    use freefall_ui_core::theme::buddy::Speed;

    #[test]
    fn private_mode_gate_fails_closed_when_empty() {
        let err = resolve_capture_target_gate(CaptureMode::App, "   ").unwrap_err();
        assert!(err.contains("Private mode"));
        assert_eq!(
            resolve_capture_target_gate(CaptureMode::App, "notepad"),
            Ok(Some("notepad"))
        );
        assert_eq!(resolve_capture_target_gate(CaptureMode::Screen, ""), Ok(None));
    }

    #[test]
    fn invalid_key_is_never_accepted_even_with_force() {
        assert!(!should_accept_key_save(ApiState::InvalidKey, Some(401), false));
        assert!(!should_accept_key_save(ApiState::InvalidKey, Some(401), true));
        assert!(!should_accept_key_save(ApiState::AccessDenied, Some(403), true));
        assert!(!should_accept_key_save(ApiState::QuotaExceeded, Some(402), true));
        assert!(!should_accept_key_save(ApiState::ModelUnavailable, Some(404), true));
        assert!(should_accept_key_save(ApiState::ModelUnavailable, Some(200), false));
        assert!(!should_accept_key_save(ApiState::Offline, None, false));
        assert!(should_accept_key_save(ApiState::Offline, None, true));
        assert!(should_accept_key_save(ApiState::Ready, Some(200), false));
        assert!(should_accept_key_save(ApiState::Authenticated, Some(200), false));
    }

    #[test]
    fn numeric_and_named_speed_patches_sync_cleanly() {
        let mut s = Settings::default();
        let num_patch = serde_json::json!({ "speed": 0.9 });
        let out = apply_speed_fields(num_patch.as_object().unwrap(), &mut s);
        assert_eq!(out, Some(Speed::Fast));
        assert!((s.speed - 0.9).abs() < 1e-9);
        assert_eq!(s.cursor_speed, Speed::Fast);

        let named_patch = serde_json::json!({ "cursor_speed": "slow" });
        let out2 = apply_speed_fields(named_patch.as_object().unwrap(), &mut s);
        assert_eq!(out2, Some(Speed::Slow));
        assert_eq!(s.cursor_speed, Speed::Slow);
    }
}
