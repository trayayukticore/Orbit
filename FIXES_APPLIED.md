# Orbit v0.3.0 — Applied Fixes & Changes (`FIXES_APPLIED.md`)

**Branch:** `feat/orbit-v0.3.0-repair`  
**Company:** Traya Yukti Core

## Summary of Code Modifications

### 1. API Key Validation, 14 API States & Capability Registry
- **`clients/ui-core/src/settings.rs`**
  - Added `ThemeAppearance` (`Dark`, `Light`, `System`), `Settings.appearance` (default `Dark`), `Settings.robot_companion` (default `true`), `Settings.local_endpoint`, `Settings.local_backend`, and serde alias `let_model_see_orbit`.
  - Added `"LM Studio"`, `"Local OpenAI-Compatible"`, `brain_launch::ProviderCapabilities`, and `brain_launch::capabilities(provider, model)` with vision capability detection.
  - Added `("en-IN", "English (India)")` and `("te", "Telugu")` to `LANGUAGES`.
  - Added `key_check::ApiState` (14 granular states: `NOT_CONFIGURED`, `CHECKING`, `AUTHENTICATED`, `MODEL_AVAILABLE`, `READY`, `INVALID_KEY`, `ACCESS_DENIED`, `MODEL_UNAVAILABLE`, `RATE_LIMITED`, `QUOTA_EXCEEDED`, `NETWORK_ERROR`, `TIMEOUT`, `OFFLINE`, `UNSUPPORTED_CAPABILITY`), `ApiDiagnostic`, and `key_check::classify`.
- **`clients/windows-app/src/secrets.rs`**
  - Implemented `parse_http_endpoint`, `parse_models_response`, `check_model_in_list`, `validate_provider_http`, and `winhttp_get_full` with bounded timeouts (`WinHttpSetTimeouts(3000, 4000, 5000, 6000)`).

### 2. Asynchronous Worker, Session Safety & Audio Fixes
- **`clients/windows-app/src/brain.rs`**
  - Added non-blocking `begin_start`, `mark_ready_child`, and `explain_timeout_or_exit` so launching the Python brain no longer blocks the STA UI thread.
- **`clients/windows-app/src/app.rs`**
  - Added dedicated background worker (`spawn_bg_worker`, `BgJob`, `BgResult`, `WM_BG_RESULT`) and monotonic generation tokens (`validation_gen`, `session_gen`, `brain_gen`, `update_gen`) to discard stale results after provider switching or session teardown.
  - Enforced `resolve_capture_target_gate` (Private Mode fails closed when target is empty) and `should_accept_key_save` (invalid/denied keys are rejected; optional `force` only permitted for transient `OFFLINE`/`NETWORK_ERROR`/`TIMEOUT`).
  - Wired `begin_talk` / `finish_talk` across `PageAction::{TalkDown, TalkUp, ToggleTalk}` and `HotkeyEvent::{TalkDown, TalkUp}`, emitting only `UiCommand::TalkUp` (removing duplicate `UiCommand::AudioEnd`).
  - Added `apply_speed_fields` to synchronize numeric `speed` and named `cursor_speed` (`slow`/`normal`/`fast`) and fixed initial overlay speed lookup.
  - Disposed stale sessions (`close_active_session`) whenever privacy, disclosure, safety, drawing visibility, voice, or provider settings change.
  - Added unit tests (`private_mode_gate_fails_closed_when_empty`, `invalid_key_is_never_accepted_even_with_force`, `numeric_and_named_speed_patches_sync_cleanly`).
- **`clients/windows-app/src/ipc.rs`**
  - Added `PageAction::{TalkDown, TalkUp, TestConnection, ProbeLocalModels, RefreshDiagnostics, ClearHistory}` and `force: bool` on `PageAction::SaveKey`.

### 3. Companion Overlay & WebView2 CSP Redesign
- **`clients/ui-core/src/buddy.rs`** & **`clients/windows-app/src/overlay/{mod.rs, window.rs, render.rs}`**
  - Added `OverlayCommand::SetRobotMode(bool)` and `D2dRenderer::draw_robot_companion` rendering Orbit's rounded chassis, black visor, state eyes, tilted green-to-orange orbital ring, and golden 4-point star.
- **`clients/windows-app/ui/{app.css, popover.*, settings.*, onboarding.*, history.*, share.html}`** & **`clients/windows-app/src/webview.rs`**
  - Migrated to Orbit v0.3.0 Dark/Light theme (`#08090B`, `#111318`, `#181B21`, `#00E676`, `#FFD600`, `#FF6500`, `#FF1744`).
  - Removed 100% of inline `<style>` tags, `style="..."` attributes, and `.style` mutations; enforced via new `webview::tests::embedded_html_and_js_have_no_inline_styles`.
  - Added press-and-hold mic button handling (`pointerdown`/`pointerup`), Splash status banner, Onboarding Welcome + Try Demo controls, AI Provider test/probe panel, Diagnostics tab, and History Clear button.

### 4. Versioning, Update Feed & Packaging
- **`clients/Cargo.toml`, `clients/Cargo.lock`, `clients/windows-app/manifest/Freefall.manifest`, `clients/windows-app/assets/orbit.rc`, `pyproject.toml`, `src/freefall/__init__.py`, `clients/windows/packaging/Freefall.wxs`, `clients/windows/packaging/build-msi.ps1`**
  - Updated version metadata to `0.3.0` (`Traya Yukti Core` publisher/company metadata).
- **`src/freefall/update.py` & `tests/test_update.py`**
  - Switched `FEED_REPO` to `"trayayukticore/Orbit"` and `USER_AGENT` to `"Orbit-update-check"`; aligned `tests/test_update.py` assertion with `update.USER_AGENT`.
- **`clients/windows/packaging/build-portable.ps1` & `THIRD-PARTY-NOTICES.txt`**
  - Created reproducible portable x64 ZIP builder bundling `Orbit.exe`, `freefall-windows.exe`, `WebView2Loader.dll`, isolated Python 3.12 runtime + `freefall` package + `pywin32.pth`, `LICENSE`, `THIRD-PARTY-NOTICES.txt`, and `README.txt`.
- **`clients/windows-app/src/bin/setup.rs`, `clients/windows-app/Cargo.toml`, `clients/windows-app/build.rs`, `clients/windows/packaging/build-installer.ps1`**
  - Added single-file self-extracting `.exe` installer/uninstaller (`Orbit-Setup-0.3.0-x64.exe`, standalone PE with zero `WebView2Loader.dll` imports, `ORBITSFX` EOF trailer, silent CLI flags, Desktop & Start Menu `.lnk` shortcuts, `HKCU\...\Uninstall\Orbit`, and isolated self-test verification).

### 5. Real Desktop Execution, Model Defaults, STT Fallback & Honest UX
- **`clients/ui-core/src/settings.rs`**
  - Updated default model (`gpt-4o`) and `PROVIDERS` defaults (`OpenRouter: google/gemini-2.5-flash`, `OpenAI: gpt-4o`, `Anthropic: claude-sonnet-4-5-20250929`, `Gemini: gemini-2.5-flash`, `DeepSeek: deepseek-chat`), added `brain_launch::pick_best_model`, and accepted HTTP 200 validated keys even when default alias is absent while promoting to an available vision model.
- **`clients/core/src/{backend.rs,session.rs}`, `clients/windows/{Cargo.toml,src/keys.rs,src/win/input.rs}`, `clients/windows-app/src/app.rs`**
  - Added `Input::open_target`, safe `resolve_open_alias` + `ShellExecuteW` Windows execution for `open <target>`, COM MTA initialization guard (`freefall_windows::win::init()` / `CoUninitialize`) on the Orbit session thread, `UiEvent::FlyTarget` overlay flight animation, and `Client::report_disconnected` surfacing session startup errors.
- **`src/freefall/cli.py`, `tests/test_voice_local.py`, `clients/windows-app/src/brain.rs`, `clients/windows-app/src/app.rs`**
  - Added Gemini STT fallback in `serve_notes` when `OPENAI_API_KEY` is absent and `GEMINI_API_KEY` is present, forwarded `local_endpoint` as `FREEFALL_<VENDOR>_BASE_URL`, added `pending_talk_down`/`pending_audio`/`pending_talk_up` buffering during cold connection, and added startup pre-connect when already onboarded.
- **`clients/windows-app/{src/windows_ui.rs,src/app.rs,ui/popover.*,ui/onboarding.*,ui/app.css}`**
  - Adjusted Popover size (`372x610`), always exposed **Drive** mode with Win32 confirmation dialog and session reconnect, added Dry-run notice + 1-click **Switch to Drive Mode**, surfaced STT and Background Private-mode hints, and replaced the fake onboarding practice preview with real local capture + Python runtime readiness checks.
