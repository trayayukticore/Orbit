# Orbit — Complete Repository & Engineering Audit (`PROJECT_AUDIT.md`)

**Branch:** `feat/orbit-v0.3.0-repair` (branched from `5ec62e4`)
**Company:** Traya Yukti Core
**Product:** Orbit (`Orbit.exe`, target release `v0.3.0` from `v0.2.0`)
**Audit Host:** Windows 11 x64 (`10.0.26300.0`), non-elevated (`asInvoker`), Rust `1.98.1` (`x86_64-pc-windows-gnu` runtime + `x86_64-pc-windows-msvc` target check), Python `3.12.13` (`.venv`), `.NET Runtime` present (no `.NET SDK` / WiX CLI / Visual Studio Build Tools locally).

---

## 1. Existing Architecture Inventory

| Layer | Location | Role | Current Condition |
|---|---|---|---|
| Python Brain (`freefall`) | `src/freefall/` | Planner, decision backends, provider HTTP adapters (`openai_responses`, `anthropic`, `gemini`, `deepseek`, `openrouter`, `openai_compatible`, `chatgpt`, `gemini_live`, `openai_realtime`, `vercel`, `fake`), safety gate (`safety/gate.py`), local & cloud STT (`audio/`), MCP server, WebSocket session server (`server/`), update verifier (`update.py`). | Functional; `update.py` still points `FEED_REPO = "walidboulanouar/freefall"` with empty `update_keys.json` (`"keys": []`). |
| Protocol v1 | `protocol/freefall-protocol.v1.json` | 33 event types, binary frames (`>BdI`), modes (`dry-run`, `background`, `drive`, `guide`), capabilities. | Complete and verified against `clients/core/tests/spec.rs`. |
| Rust Client Core | `clients/core/src/` | OS-neutral protocol client, `ConfirmPolicy::{Deny, Approve, Ask}`, `KillSwitch`, `InputArbiter`, `FrameGuard`, `CaptureScope`, line parser, `UiSink` / `UiCommand`. | Functional (`24 unit + 7 brain_e2e + 19 session_fake + 3 spec`). |
| OS-Neutral UI Logic | `clients/ui-core/src/` | Companion (`buddy`, `flight`), `draw` parser & placement, `shortcuts`, `onboarding`, `disclosure`, `settings`, `arbiter_ext`, `gate`, `audio`, `theme`. | Functional (`37 unit`); `key_check::Verdict` only exposes 4 coarse states rather than granular provider/model/capability validation states; `cargo fmt` needed. |
| Windows Headless Backend | `clients/windows/src/` | WGC screen/window capture + continuous `WinCaptureStream`, Win32 UIA tree/actions (`win/ax.rs`), `SendMessage` background actions, `SendInput` drive + hooks, packaging scripts (`Freefall.wxs`, `build-msi.ps1`). | Functional (`44 unit + 1 brain_platform + 4 single-process e2e_windows`); Chromium lazy UIA retry in place. |
| Windows Desktop App (`Orbit.exe`) | `clients/windows-app/` | Single-instance tray app (`Orbit.exe` + `orbit.ico`), WebView2 chrome (`ui/`), Direct2D/DirectComposition overlay (`overlay/`), WASAPI capture/render & offline `SpeechSynthesizer` (`audio/`), `WH_KEYBOARD_LL`/`WH_MOUSE_LL` + Raw Input Esc liveness (`hotkeys.rs`), Credential Manager (`secrets.rs`), brain supervisor (`brain.rs`). | Compiles and passes 19 unit + 3 hardening tests, **but contains 12 confirmed defects documented below**. |
| CI & Workflows | `.github/workflows/` | `ci.yml`, `codeql.yml`, `release.yml`, `scorecard.yml`. | Untracked locally due to missing GitHub OAuth `workflow` scope; `ci.yml`/`release.yml` need Orbit v0.3.0 consistency review without breaking `test_release_files.py`. |

---

## 2. Confirmed Defects & Baseline Audit (Issues 01–12)

| ID | Location | Root Cause Verified in Code | Impact |
|---|---|---|---|
| **ISSUE 01** | `clients/windows-app/src/app.rs:1155-1158` | `PageAction::SaveKey` writes the secret to Credential Manager *before* calling `secrets::check_api_key_http`. | Overwrites any working API key with an invalid key. |
| **ISSUE 02** | `clients/windows-app/src/app.rs:1158` | Result of `secrets::check_api_key_http(&provider, &key)` is discarded (`let _ = ...`). | Invalid/denied/rate-limited keys are accepted silently; user sees no error status. |
| **ISSUE 03** | `clients/windows-app/src/app.rs` (`SaveKey`, `CheckUpdates`, `OpenUpdate`, `ensure_session_connected`, `process_maintenance_tick`) | Blocking WinHTTP TLS calls, Python CLI update subprocesses, HTTPS downloads, and 15 s brain startup polling run directly on the STA UI thread. | Popover, settings, and tray message loop freeze during network calls or brain startup. |
| **ISSUE 04** | `clients/windows-app/src/app.rs:941-959` | When `capture_mode == CaptureMode::App` and `private_app` is empty, `ensure_session_connected` hits `else { CaptureScope::FullScreen { display } }`. | **Safety invariant breach:** silently captures whole screen in Private Mode when no target app is selected. |
| **ISSUE 05** | `src/freefall/update.py:45`, `src/freefall/update_keys.json` | `FEED_REPO` still points to `"walidboulanouar/freefall"` (`USER_AGENT = "Freefall-update-check"`, `keys: []`). | Attempting update checks queries the wrong GitHub repository; automatic/remote updates must remain guarded/off until Orbit owns signed release manifests. |
| **ISSUE 06** | `clients/windows-app/src/app.rs:1035-1038`, `ui/popover.js:177` | `#btn-talk` uses a plain `click` event to post `toggle_talk`, and `app.rs` returns a placeholder string (`"Hold your talk hotkey or type in Ask (Voice capture lands in P4)."`). | In-app microphone button does not record audio. |
| **ISSUE 07** | `clients/windows-app/src/app.rs:1899-1906` + `clients/core/src/session.rs:592-595` | `HotkeyEvent::TalkUp` sends `UiCommand::AudioEnd` *and then* `UiCommand::TalkUp`, while `ClientSession::handle_ui_command(TalkUp)` already emits `input.audio.end`. | Every completed push-to-talk clip transmits two `input.audio.end` events. |
| **ISSUE 08** | `clients/windows-app/src/webview.rs:5`, `ui/*.html`, `ui/*.js` | CSP sets `style-src 'self'` (blocking inline `<style>` blocks and inline `style="..."` attributes), yet all 5 HTML files and `popover.js`/`settings.js` inject inline `<style>` and `style="..."`. | Inline styles are rejected by WebView2 CSP at runtime. |
| **ISSUE 09** | `clients/windows-app/src/app.rs:373,1442` vs `ui/settings.js:155,160` | `#rng-speed` sends numeric `speed` (`0`, `0.5`, `1`) while `apply_settings_patch` expects string `speed`; `#cursor-speed-seg` sends `cursor_speed` (`slow`/`normal`/`fast`) which `apply_settings_patch` ignores; `app.rs:373` sends `settings.speed` instead of `settings.cursor_speed` to the overlay. | Speed slider and cursor speed toggles silently do nothing at runtime. |
| **ISSUE 10** | `clients/windows-app/src/app.rs:1135-1147,1451-1532` | `SetPrivacy` does not close/refresh active sessions; `apply_settings_patch` does not dispose sessions or notify `SetCaptureScope`/`SetMode` when privacy, `let_model_see_freefall`, `drawings_visible`, `drawing_on`, `confirm_risky`, `drive_consent`, `voice_on`, or `app_notes_enabled` change. | Old sessions retain stale capture scopes, capabilities, and confirmation/privacy settings. |
| **ISSUE 11** | `.github/workflows/{ci,release}.yml` | Workflows excluded from pushed `main` due to OAuth scope; `ci.yml` / `release.yml` need Orbit v0.3.0 artifact parity verification. | No automated CI/release runs on GitHub until workflows are restored with `workflow` scope. |
| **ISSUE 12** | `clients/windows-app/`, `clients/ui-core/`, `docs/`, packaging | Version still `0.2.0`; UI chrome uses legacy warm-white / Freefall palette tokens instead of Orbit dark/light brand theme; `Settings` lacks several requested categories (Provider Setup w/ 14 API states & capability matrix, Splash, Diagnostics tab, Local Model inspector, Robot Companion option). | Incomplete product polish and missing runtime UX surfaces for Orbit `v0.3.0`. |

---

## 3. Formatting & Baseline Findings
- `cargo fmt --manifest-path clients/Cargo.toml --all -- --check` exits `1` (formatting drift across `clients/`).
- Latest workspace baseline prior to v0.3.0 fixes: all Rust crates compiled cleanly with `--locked`, `183` Rust workspace tests passed, single-process `e2e_windows` passed 4/4, MSI pytest suite passed 8/8 (`test_msi_paths.py`, `test_msi_rustflags.py`).
- Missing local tooling: MSVC linker (`cl.exe`), Windows SDK (`signtool.exe`), `.NET SDK` / WiX CLI (`wix.exe`), and live cloud provider API keys (provider HTTP tests will run against local mock HTTP servers unless keys exist).
