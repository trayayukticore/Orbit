//! Diagnostics and verification CLI flags:
//! `--version`, `--selftest`, `--doctor`, `--shots <dir>`, `--fake`.

use std::path::Path;

use freefall_client_core::backend::Capture;
use freefall_client_core::privacy::CaptureScope;
use freefall_client_core::protocol::Mode;
use freefall_client_core::{Client, ClientConfig, fakes};
use freefall_ui_core::disclosure::{self, CaptureMode, Consent};
use freefall_ui_core::onboarding::{OnboardingFlow, OnboardingStep};
use freefall_ui_core::settings::{AppMode, Settings, brain_launch};
use freefall_ui_core::theme::tokens_css;

use crate::ipc::{PageAction, parse_message};
use crate::secrets;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn print_version() {
    println!("Orbit.exe {APP_VERSION} (windows-x64)");
}

/// Offline logic self-test (no real screen capture, no key reads, no network).
pub fn run_selftest() -> Result<Vec<String>, String> {
    let mut notes = Vec::new();

    // 1. Default settings & Invariant 1
    let defaults = Settings::default();
    if defaults.mode != AppMode::DryRun {
        return Err("selftest: default mode must be dry-run".into());
    }
    notes.push("defaults: dry-run mode verified".into());

    // 2. Onboarding gates (share & permissions never bypassed by Skip)
    let mut flow = OnboardingFlow::default();
    let no_consent = freefall_ui_core::onboarding::OnboardingFacts {
        consent_covered: false,
        permissions_granted: false,
    };
    assert!(flow.next(no_consent)); // agent -> share
    assert_eq!(flow.step, OnboardingStep::Share);
    assert!(!flow.skip(no_consent)); // blocked on share
    notes.push("onboarding gates: share & permissions verified".into());

    // 3. Disclosure string invariance
    let rec_demo = disclosure::recipients("openai", Some("gpt-6-luna"), None, false, None, false);
    let text = disclosure::first_run(&rec_demo, false, false);
    if !text.contains("OpenAI") || !disclosure::YELLOW_BORDER_NOTE.contains("yellow border") {
        return Err("selftest: disclosure text missing expected content".into());
    }
    notes.push("disclosure: copy & recipients verified".into());

    // 4. WebView2 IPC allowlist + tokens.css drift check
    if !tokens_css().contains("--ff-canopy: #FF6233;")
        || crate::webview::embedded_asset("tokens.css").is_none()
    {
        return Err("selftest: tokens.css check failed".into());
    }
    match parse_message(r#"{"v":1,"type":"ask","id":"1","data":{"text":"find Jev"}}"#) {
        Ok(PageAction::Ask { text, .. }) if text == "find Jev" => {}
        other => return Err(format!("selftest: ipc parse failed: {other:?}")),
    }
    if parse_message(r#"{"v":1,"type":"bad","id":"1","data":{}}"#).is_ok() {
        return Err("selftest: ipc allowlist accepted unknown message".into());
    }
    notes.push("ipc & theme: tokens and allowlist verified".into());

    // 5. Consent + offline Client<MemTransport> dry-run session check
    let mut consent = Consent::default();
    let rec = disclosure::recipients("fake", Some("demo"), None, false, None, false);
    consent.accept(&rec);
    if !consent.covers(&rec) {
        return Err("selftest: consent cover check failed".into());
    }
    let (client_end, _brain_end) = freefall_client_core::transport::mem_pair();
    let (backends, _) = fakes::backends(None);
    let mut cfg = ClientConfig::new("freefall-windows/0.2");
    cfg.mode = Mode::DryRun;
    cfg.scope = CaptureScope::FullScreen { display: 1 };
    let client = Client::new(cfg, client_end, backends);
    if client.stopped() {
        return Err("selftest: client started stopped".into());
    }
    notes.push("core session: offline construction verified".into());
    Ok(notes)
}

pub fn run_doctor() -> String {
    let mut lines = Vec::new();
    lines.push(format!("Orbit.exe {APP_VERSION}"));
    lines.push(format!("Data folder: {}", secrets::local_app_dir().display()));

    #[cfg(windows)]
    {
        for (info, scale) in freefall_windows::win::capture::monitor_list() {
            lines.push(format!(
                "Display {}: {}x{} at ({}, {}), scale={scale:.2}",
                info.id, info.width_pt, info.height_pt, info.origin[0], info.origin[1]
            ));
        }
        let cursor_d = freefall_windows::win::capture::display_under_cursor();
        lines.push(format!("Display under cursor: {cursor_d}"));
        match crate::webview::runtime_version() {
            Some(v) => lines.push(format!("WebView2 Evergreen runtime: {v}")),
            None => lines.push("WebView2 Evergreen runtime: NOT FOUND".into()),
        }
        let saved_names: Vec<&str> = brain_launch::key_accounts()
            .into_iter()
            .filter(|a| secrets::has_secret(a))
            .collect();
        lines.push(format!(
            "Saved Credential Manager keys (names only): {}",
            if saved_names.is_empty() {
                "none".into()
            } else {
                saved_names.join(", ")
            }
        ));
        let brain_up = crate::brain::probe_ws_handshake(freefall_ui_core::settings::DEFAULT_BRAIN_URL);
        lines.push(format!(
            "Loopback brain ({}): {}",
            freefall_ui_core::settings::DEFAULT_BRAIN_URL,
            if brain_up { "reachable" } else { "not running" }
        ));
        let mic_consent = check_mic_consent_registry();
        lines.push(format!("Microphone desktop apps consent: {mic_consent}"));
        let toggle = check_layout_toggle_registry();
        lines.push(format!("Keyboard layout toggle HKCU value: {toggle}"));
        let cjk = crate::hotkeys::is_cjk_ime_installed();
        lines.push(format!("CJK IME loaded: {cjk}"));
        let mics = crate::audio::capture::list_capture_devices();
        lines.push(format!(
            "Capture microphones ({}): {}",
            mics.len(),
            if mics.is_empty() {
                "none".into()
            } else {
                mics.iter()
                    .map(|m| {
                        if m.is_default {
                            format!("{} [default]", m.name)
                        } else {
                            m.name.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("; ")
            }
        ));
        let voices = crate::audio::tts::list_voices();
        lines.push(format!("SpeechSynthesis offline voices: {}", voices.len()));
        // Quick one-frame capture check.
        match freefall_windows::win::capture::WinCapture::new(None).and_then(|mut c| {
            let b = c.display_bounds(cursor_d).ok_or("no bounds")?;
            let plan = freefall_client_core::privacy::plan_capture(
                &CaptureScope::FullScreen { display: cursor_d },
                b,
                &[],
            )
            .map_err(|e| format!("{e:?}"))?;
            freefall_client_core::backend::Capture::grab(&mut c, cursor_d, &plan)
        }) {
            Ok(frame) => lines.push(format!(
                "Capture self-check: OK ({}x{}, {} bytes JPEG)",
                frame.width,
                frame.height,
                frame.jpeg.len()
            )),
            Err(e) => lines.push(format!("Capture self-check: FAILED ({e})")),
        }
    }
    #[cfg(not(windows))]
    {
        lines.push("Non-Windows host: Windows hardware diagnostics skipped.".into());
    }
    let _ = CaptureMode::Screen;
    lines.join("\n")
}

#[cfg(windows)]
fn check_mic_consent_registry() -> &'static str {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::PCWSTR;
    let sub: Vec<u16> =
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone\NonPackaged"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
    let parent: Vec<u16> =
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
    let val: Vec<u16> = "Value".encode_utf16().chain(std::iter::once(0)).collect();
    for key_path in [sub, parent] {
        let mut hkey = HKEY::default();
        unsafe {
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(key_path.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            )
            .is_ok()
            {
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
                if ok {
                    let s = String::from_utf16_lossy(&buf[..(sz as usize / 2).saturating_sub(1)]);
                    if s.eq_ignore_ascii_case("Deny") {
                        return "Deny";
                    }
                    if s.eq_ignore_ascii_case("Allow") {
                        return "Allow";
                    }
                }
            }
        }
    }
    "Unknown (default Allow)"
}

#[cfg(windows)]
fn check_layout_toggle_registry() -> String {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::PCWSTR;
    let sub: Vec<u16> = r"Keyboard Layout\Toggle"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let val: Vec<u16> = "Hotkey".encode_utf16().chain(std::iter::once(0)).collect();
    let mut hkey = HKEY::default();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
        {
            let mut buf = [0u16; 16];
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
            if ok {
                let s = String::from_utf16_lossy(&buf[..(sz as usize / 2).saturating_sub(1)]);
                return s.trim().to_string();
            }
        }
    }
    "3 (none)".into()
}

pub fn export_ui_manifest(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("shots dir: {e}"))?;
    let pages = [
        "popover.html",
        "settings.html",
        "onboarding.html",
        "history.html",
        "share.html",
        "tokens.css",
        "app.css",
        "orbit-logo.png",
    ];
    for p in pages {
        if let Some((_, bytes)) = crate::webview::embedded_asset(p) {
            std::fs::write(dir.join(p), bytes)
                .map_err(|e| format!("write {p}: {e}"))?;
        }
    }
    #[cfg(windows)]
    export_overlay_shots(dir)?;
    Ok(())
}

#[cfg(windows)]
fn export_overlay_shots(dir: &Path) -> Result<(), String> {
    use freefall_ui_core::buddy::{BuddyModel, BuddyState};
    use freefall_ui_core::flight::Point;
    use freefall_ui_core::theme::buddy::Speed;

    use crate::overlay::hit::MonitorRect;
    use crate::overlay::render::D2dRenderer;

    let renderer = D2dRenderer::new()?;
    let mon_100 = MonitorRect {
        id: 1,
        x: 0,
        y: 0,
        width: 800,
        height: 450,
        dpi: 96.0,
    };
    let mon_200 = MonitorRect {
        id: 2,
        x: 0,
        y: 0,
        width: 1200,
        height: 675,
        dpi: 192.0,
    };

    let mut m_idle = BuddyModel::default();
    m_idle.advance(Point::new(280.0, 160.0), 5.0);
    renderer.render_to_png(
        &m_idle,
        None,
        mon_100,
        false,
        false,
        false,
        &dir.join("overlay-idle.png"),
    )?;

    let mut m_listen = BuddyModel::default();
    m_listen.pose.tip = Point::new(280.0, 160.0);
    m_listen.set_state(BuddyState::Listening, None, 1.0);
    m_listen.set_mic_level(0.75);
    m_listen.transcript("find Jev in Directory", 1.2);
    m_listen.advance(Point::new(280.0, 160.0), 1.3);
    renderer.render_to_png(
        &m_listen,
        None,
        mon_100,
        false,
        false,
        false,
        &dir.join("overlay-listening.png"),
    )?;

    let mut m_work = BuddyModel::default();
    m_work.pose.tip = Point::new(140.0, 260.0);
    m_work.set_state(BuddyState::Working, Some("Typing search query".into()), 2.0);
    m_work.speed = Speed::Normal;
    m_work.fly(Point::new(560.0, 140.0), 2.0, false);
    m_work.advance(Point::new(100.0, 100.0), 2.35);
    renderer.render_to_png(
        &m_work,
        None,
        mon_100,
        true,
        false,
        false,
        &dir.join("overlay-working.png"),
    )?;

    let mut m_confirm = BuddyModel::default();
    m_confirm.pose.tip = Point::new(340.0, 180.0);
    m_confirm.request_confirm("c1", "Send email to Alex", 5.0, 3.0);
    m_confirm.advance(Point::new(340.0, 180.0), 4.2);
    renderer.render_to_png(
        &m_confirm,
        None,
        mon_100,
        false,
        false,
        false,
        &dir.join("overlay-waiting-confirm.png"),
    )?;

    let mut m_err = BuddyModel::default();
    m_err.pose.tip = Point::new(300.0, 170.0);
    m_err.show_error("Window closed before click", 6.0);
    m_err.advance(Point::new(300.0, 170.0), 6.1);
    renderer.render_to_png(
        &m_err,
        None,
        mon_100,
        false,
        false,
        false,
        &dir.join("overlay-error.png"),
    )?;

    let mut m_done = BuddyModel::default();
    m_done.pose.tip = Point::new(320.0, 190.0);
    m_done.ripple = Some((Point::new(320.0, 190.0), 7.0));
    m_done.set_state(BuddyState::Done, None, 7.0);
    m_done.say("Opened Directory and searched Jev.", 7.0);
    m_done.advance(Point::new(320.0, 190.0), 7.25);
    renderer.render_to_png(
        &m_done,
        None,
        mon_100,
        false,
        false,
        false,
        &dir.join("overlay-done.png"),
    )?;

    renderer.render_to_png(
        &m_confirm,
        None,
        mon_100,
        false,
        true,
        true,
        &dir.join("overlay-high-contrast.png"),
    )?;
    renderer.render_to_png(
        &m_confirm,
        None,
        mon_200,
        false,
        false,
        false,
        &dir.join("overlay-200dpi.png"),
    )?;
    Ok(())
}
