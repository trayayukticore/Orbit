# Orbit v0.3.0 — Bug Report (`BUG_REPORT.md`)

**Repository:** `trayayukticore/Orbit` (branch `feat/orbit-v0.3.0-repair`, base commit `5ec62e4`)  
**Company:** Traya Yukti Core

Every bug below was directly verified by source inspection, compiler/test checks, or packaging execution on Windows 11 x64 (`10.0.26300.0`).

| Bug ID | Area | Severity | Verified Root Cause | Status |
|---|---|---|---|---|
| **ISSUE-01** | API Key Saving (`app.rs`) | High | `PageAction::SaveKey` called `secrets::write_secret` *before* validating credentials, overwriting valid keys with invalid inputs. | **Fixed** |
| **ISSUE-02** | API Validation Handling (`app.rs`, `secrets.rs`, `settings.rs`) | High | `let _ = secrets::check_api_key_http(...)` ignored validation status, HTTP codes, model checks, and errors. | **Fixed** |
| **ISSUE-03** | UI Thread Blocking (`app.rs`, `brain.rs`, `secrets.rs`) | High | `SaveKey`, `CheckUpdates`, `OpenUpdate`, `ensure_session_connected`, and daily update checks performed blocking WinHTTP TLS/CLI/15 s polling synchronously on the STA UI thread. | **Fixed** |
| **ISSUE-04** | Private Mode Fail-Closed (`app.rs`) | Critical (Safety) | `ensure_session_connected` fell back to `CaptureScope::FullScreen` when `capture_mode == CaptureMode::App` and `private_app` was empty. | **Fixed** |
| **ISSUE-05** | Upstream Update Feed & Agent (`update.py`, `test_update.py`) | Medium | `FEED_REPO` referenced `"walidboulanouar/freefall"` (`USER_AGENT = "Freefall-update-check"`, `keys: []`). | **Fixed** (guarded/off by default until Orbit release signing keys exist) |
| **ISSUE-06** | Microphone Button (`popover.js`, `app.rs`, `ipc.rs`) | Medium | `#btn-talk` emitted `toggle_talk`, which only set a `"Voice capture lands in P4"` placeholder message. | **Fixed** |
| **ISSUE-07** | Duplicate Audio Completion (`app.rs`, `session.rs`) | Medium | `HotkeyEvent::TalkUp` emitted both `UiCommand::AudioEnd` and `UiCommand::TalkUp`, and `ClientSession::handle_ui_command(TalkUp)` already emitted `input.audio.end`. | **Fixed** |
| **ISSUE-08** | Strict CSP Inline Style Blocks (`webview.rs`, `ui/*.html`, `ui/*.js`) | High | `CSP_HEADER` enforces `style-src 'self'`, while all 5 `.html` pages and `popover.js`/`settings.js`/`history.js` injected `<style>` tags and `style=` / `.style` assignments. | **Fixed** |
| **ISSUE-09** | Speed Control Mismatch (`app.rs`, `settings.js`) | Medium | `#rng-speed` sent float values while `app.rs` parsed string `"slow"/"normal"/"fast"`, ignoring `#cursor-speed-seg` (`cursor_speed`) and passing `settings.speed` instead of `settings.cursor_speed` on init. | **Fixed** |
| **ISSUE-10** | Stale Sessions on Settings Change (`app.rs`) | High | `SetPrivacy` and privacy/capability/consent/voice patches did not tear down active sessions or invalidate in-flight background requests. | **Fixed** |
| **ISSUE-11** | CI / Release Automation (`ci.yml`, `release.yml`, packaging) | Medium | Packaging and workflows referenced `0.2.0` and lacked Orbit portable bundle tooling for environments without `.NET SDK`/WiX. | **Fixed / Documented** (`build-portable.ps1` added; WiX MSI remains CI/.NET-SDK-gated) |
| **ISSUE-12** | Product Branding, Theme & UX Gaps (`ui/*`, `overlay/render.rs`, `orbit.rc`, manifests) | Medium | Version `0.2.0`, legacy Freefall palette tokens, missing Splash/Diagnostics/Local AI UI, and default triangle companion instead of Orbit robot companion option. | **Fixed** |
| **BUG-13** | Portable Bundler System-Python Pick (`build-portable.ps1`) | High | `(Get-Command python).Source` picked global Python 3.10 (~1.96 GB global `site-packages`) instead of `.venv` Python 3.12, and omitted `pywin32.pth` causing `ModuleNotFoundError: No module named 'pywintypes'`. | **Fixed & Verified** |
| **BUG-14** | `rustc` Edition 2024 Reserved Keyword `gen` (`app.rs`) | Build Blocker | Struct/enum fields named `gen` fail in Rust 2024 edition; renamed cleanly to `job_gen`. | **Fixed & Verified** |
| **BUG-15** | `e2e_windows` Foreground Focus Race | Test Flake | `private_background_session_types_and_presses_through_ui_automation` failed once (`0x30fa8 != 0xb0e56`) when OS foreground window shifted mid-run, then passed cleanly on isolated re-run. | **Classified** (desktop focus interference) |
