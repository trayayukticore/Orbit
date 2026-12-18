# Orbit v0.3.0 Release Notes (`RELEASE_NOTES.md`)

**Product:** Orbit (`Orbit.exe` for Windows x64)  
**Version:** `0.3.0` (Unsigned Windows Release)  
**Organization:** Traya Yukti Core  
**Tagline:** *Your voice. Your desktop. Your Orbit.*

## Direct Windows Download

- **Standalone Windows `.exe` Installer:** [`Orbit-Setup-0.3.0-x64.exe`](https://github.com/trayayukticore/Orbit/releases/download/v0.3.0/Orbit-Setup-0.3.0-x64.exe) (`39,308,136` bytes, SHA-256 `a1bf2581120b527f82565238eac781ba5c83a3f863395e1edd0fe9d8330303d2`) — double-click to install per-user into `%LOCALAPPDATA%\Programs\Orbit` with Desktop & Start Menu shortcuts and Add/Remove Programs uninstaller.
- **Portable ZIP:** [`Orbit-0.3.0-Windows-x64-Portable.zip`](https://github.com/trayayukticore/Orbit/releases/download/v0.3.0/Orbit-0.3.0-Windows-x64-Portable.zip) (`38,794,064` bytes, SHA-256 `392f63c79252da3ac13a7e6b10e6698acd7062faf9cdd84e2d11df98b7c33d52`).
- Powered by Traya Yukti Core; MIT License & upstream Freefall notices preserved in `LICENSE` and `THIRD-PARTY-NOTICES.txt`.

## What Is New in v0.3.0

### Real Execution, Provider & Voice End-to-End Fixes
- **Single-File `.exe` Installer & Uninstaller:** New standalone `Orbit-Setup` binary (`--silent`, `--dir`, `--no-launch`, `--no-shortcuts`, `--uninstall`, `--purge`) bundling the application and isolated Python 3.12 brain without importing `WebView2Loader.dll`.
- **Working Model Defaults & Auto Model Promotion:** Replaced retired `gpt-5.4` defaults with current vision-capable defaults (`gpt-4o`, `gemini-2.5-flash`, `claude-sonnet-4-5-20250929`, `deepseek-chat`), accepted HTTP 200 keys whose default model alias wasn't listed while auto-promoting via `pick_best_model`.
- **Real Windows `open` Execution & COM Init:** Added `Input::open_target` / `WinInput::open_target` via `resolve_open_alias` + `ShellExecuteW` (`notepad`, `calc`, `cmd`, `chrome`, `edge`, `downloads`, etc.), initialized COM MTA (`win::init()` / `CoUninitialize`) on the session thread so UI Automation works live, wired `UiEvent::FlyTarget` to animate the companion overlay cleanly, and surfaced `report_disconnected` on session startup failures.
- **Voice STT Fallback, Audio Buffering & Endpoint Forwarding:** Added Gemini STT fallback when only `GEMINI_API_KEY` is configured, forwarded `Settings.local_endpoint` as `FREEFALL_<VENDOR>_BASE_URL` to Ollama/LM Studio/OpenAI-compatible brain children, buffered early `TalkDown`/`AudioChunk`/`TalkUp` events while the local brain connects, and enabled warm pre-connect at startup.
- **Honest Mode & Setup UX:** Always expose **Drive** mode in the popover (protected by the explicit Win32 consent confirmation dialog), added a 1-click **Switch to Drive Mode** banner when in Dry-run, surfaced STT and Background Private-mode hints, replaced the hardcoded onboarding preview string with a real local capture + Python runtime self-check, and showed live API diagnostics in onboarding.

### Reliability & Security Fixes
- **Pre-Save API Key Verification:** Cloud provider credentials and endpoints are validated off the UI thread via WinHTTP *before* overwriting any existing key in Windows Credential Manager (`ISSUE 01` & `02`).
- **Non-Blocking UI Architecture:** Network validation, local model probing, update checks, and 15 s Python brain startup polling run on an asynchronous background worker (`orbit-bg`) with generation cancellation tokens (`ISSUE 03`, `10`).
- **Fail-Closed Private Mode:** Selecting Private Mode without an active target application blocks capture with a clear message instead of silently falling back to full-screen capture (`ISSUE 04`).
- **Fixed Voice Push-to-Talk & Stream Completion:** Real `pointerdown`/`pointerup` hold recording on the UI microphone button (`ISSUE 06`) and single `UiCommand::TalkUp` completion (`ISSUE 07`).
- **Zero-Inline-Style Strict CSP UI (`ISSUE 08`), Synchronized Speed Settings (`ISSUE 09`), Orbit Theme & Robot Companion.**
