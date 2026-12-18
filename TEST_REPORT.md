# Orbit v0.3.0 — Verification & Test Report (`TEST_REPORT.md`)

**Test Host:** Windows 11 x64 (`10.0.26300.0`)  
**Toolchains:** Rust `1.98.1` (`x86_64-pc-windows-gnu` runtime + `x86_64-pc-windows-msvc` target check), Python `3.12.13` (`.venv`), WebView2 Evergreen `159.0.4402.55`

## 1. Automated Suite Summary

| Suite / Command | Passed | Failed | Skipped | Scope & Notes |
|---|---|---|---|---|
| `cargo fmt --manifest-path clients/Cargo.toml --all -- --check` | Pass | 0 | 0 | Zero formatting drift across workspace crates |
| `cargo clippy --locked --manifest-path clients/Cargo.toml --workspace --all-targets -- -D warnings` | Pass | 0 | 0 | Zero compiler/clippy warnings across all targets |
| `cargo check --locked --manifest-path clients/Cargo.toml --workspace --all-targets --target x86_64-pc-windows-msvc` | Pass | 0 | 0 | MSVC target compiles cleanly |
| `cargo test --locked --manifest-path clients/Cargo.toml --workspace` | 198 | 0 | 0 | `core`: 24 unit + 7 `brain_e2e` + 19 `session_fake` + 3 `spec` (53); `linux`: 26 unit; `ui-core`: 39 unit; `windows`: 45 unit + 1 `brain_platform` + 4 `e2e_windows` (unflagged) (50); `windows-app`: 24 lib unit (incl. strict CSP check) + 3 `Orbit-Setup` unit + 3 `harden` (30) |
| `e2e_windows` (`FREEFALL_WINDOWS_E2E=1` + `FREEFALL_PYTHON=.venv\Scripts\python.exe`, 1 test/process) | 4 | 0 | 0 | All 4 Windows E2E tests (`drive_holds_...`, `the_hooks_see_...`, `private_background_session_types_and_presses_through_ui_automation`, `full_screen_capture_...`) ran live and passed cleanly |
| `.venv\Scripts\python.exe -m pytest --tb=short` (with Git `sh.exe` on `PATH`) | 1996 | 0 | 86 | OS/hardware-gated tests skipped (e.g., macOS-only / optional extras); includes new `test_serve_notes_falls_back_to_gemini_stt_when_only_gemini_key_is_present`, update, protocol, safety, and brain suites |
| `scripts/ci/gate.py pins` & `scripts/ci/gate.py workflows` | Pass | 0 | 0 | All dependency pins & GitHub Actions workflow checks pass |
| `scripts/ci/gate.py leaks` | 0 real | 1 mock string | 0 | Pre-existing upstream test fixture path literal (`clients/ui-core/src/settings.rs:1884` `C:\Users\u\...`) |

## 2. Packaged Binary & Runtime Verification (`Orbit.exe 0.3.0` & `Orbit-Setup-0.3.0-x64.exe`)

| Check | Outcome | Observed Evidence |
|---|---|---|
| Portable build (`build-portable.ps1 -Version "0.3.0"`) | **PASS** | `BUNDLE_OK 0.3.0`; built `Orbit-0.3.0-Windows-x64-Portable.zip` (`38,794,064` bytes, SHA-256 `392f63c79252da3ac13a7e6b10e6698acd7062faf9cdd84e2d11df98b7c33d52`) |
| Single-file `.exe` installer (`build-installer.ps1 -Version "0.3.0"`) | **PASS** | Built `Orbit-Setup-0.3.0-x64.exe` (`39,308,136` bytes, SHA-256 `a1bf2581120b527f82565238eac781ba5c83a3f863395e1edd0fe9d8330303d2`), PE import check confirmed zero `WebView2Loader.dll` dependency |
| Isolated silent install + `--selftest` + uninstall (`D:\orbit-install-test`) | **PASS** | `Orbit-Setup-0.3.0-x64.exe --version`, `--silent --no-launch --no-shortcuts --dir ...`, `Orbit.exe --version`, `Orbit.exe --selftest` (5/5 OK), bundled `python.exe -I -B -c "import freefall"` (`0.3.0`), `HKCU\...\Uninstall\Orbit` verified & removed cleanly via `Uninstall-Orbit.exe --uninstall --silent` |
| `Orbit.exe --version` | **PASS** | `Orbit.exe 0.3.0 (windows-x64)` |
| `Orbit.exe --selftest` | **PASS** | 5/5 offline invariant checks OK |
| `Orbit.exe --doctor` | **PASS** | Display `1536x864` detected, WebView2 `159.0.4402.55`, 1 microphone + 5 offline voices detected, local WGC frame grab OK (`1536x864`, `82,561` B JPEG) |
| `Orbit.exe --shots` | **PASS** | Exported 8 Direct2D overlay PNG states (including `200% DPI` and `high-contrast`) + UI assets; inspected visually via image reader |
| Path with spaces + non-English chars (`Orbit Space αβ` junction) | **PASS** | `Orbit.exe --version`, `--selftest`, bundled `python.exe -B -m freefall.cli --version`, and headless `fake:demo` WS startup (`127.0.0.1:18765`) all succeeded |
| Dev path leakage scan (`Orbit.exe`, `freefall-windows.exe`, `README.txt`) | **PASS** | `0` local developer profile path leaks |

## 3. End-to-End Matrix Classification (Clean Honest Accounting)

| Case | Status | Verification Basis |
|---|---|---|
| TC-01..02 Onboarding / Demo mode | **PASS (Automated + CLI/Shot Verified)** | `ui-core` onboarding gate tests + `Orbit.exe --selftest` + `fake:demo` bundled brain WS check + `brain_e2e`; full interactive tray WebView2 click-through not manually UI-driven |
| TC-03..05 API key validation / Invalid key preservation / Provider switching | **PASS (Mocked Unit/Logic Verified) / BLOCKED (Live Cloud Key)** | `secrets::parse_models_response`, `key_check::classify`, `app::tests::invalid_key_is_never_accepted_even_with_force`, generation-guarded `BgJob`; **no live cloud API keys present on host** |
| TC-06..09 Voice & Desktop Actions (`Open Notepad`, text, scroll, `a little more`) | **PASS (Core/Windows E2E & Python Brain Tests)** | `private_background_session_types_and_presses_through_ui_automation`, `test_instant.py`, `test_voice_e2e.py`, `test_cli_task_input.py` |
| TC-10 Emergency Stop (`Esc` twice) | **PASS (Windows Native Hook E2E)** | `the_hooks_see_the_users_escape_twice_and_ignore_the_agents` + `esc_liveness_guard` unit test |
| TC-13 Private Mode strict scoping | **PASS (Unit + Session Fake + E2E)** | `private_mode_gate_fails_closed_when_empty`, `private_capture_stops_for_good_when_the_pid_is_reused` |
| TC-15..16 Mic permission / Multi-monitor / DPI | **PASS (Unit + Real Doctor/Shot Render)** | `overlay-200dpi.png`, negative monitor tests, real `--doctor` mic & consent probe |
| TC-18 Clean VM + WiX `.msi` install/uninstall | **BLOCKED (Infrastructure)** | No `.NET SDK` / WiX CLI (`wix.exe`) / code-signing cert / separate clean VM on this workstation |
