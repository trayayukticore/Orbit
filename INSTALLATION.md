# Orbit Installation Guide (Windows 10 / 11 x64)

Powered by **Traya Yukti Core**

## Option 1: Direct `.exe` Installer (`Orbit-Setup-0.3.0-x64.exe`, Recommended)
1. Download [`Orbit-Setup-0.3.0-x64.exe`](https://github.com/trayayukticore/Orbit/releases/download/v0.3.0/Orbit-Setup-0.3.0-x64.exe) (39,308,136 bytes) and optionally verify SHA-256 `a1bf2581120b527f82565238eac781ba5c83a3f863395e1edd0fe9d8330303d2` against `SHA256SUMS.txt`.
2. Double-click `Orbit-Setup-0.3.0-x64.exe`. It requires **no administrator rights**, **no Python**, and **no developer tools**.
3. Setup installs `Orbit.exe`, `WebView2Loader.dll`, `freefall-windows.exe`, and the bundled isolated Python brain into `%LOCALAPPDATA%\Programs\Orbit`, creates Desktop & Start Menu shortcuts, registers **Orbit** in Windows Apps & Features (`Uninstall-Orbit.exe`), and launches Orbit automatically.
   - Silent install switches for automation: `Orbit-Setup-0.3.0-x64.exe --silent [--dir <path>] [--no-launch] [--no-shortcuts]` and `--uninstall --silent`.

## After Installing — First-Run Setup
1. **Configure an AI provider (or try Demo):** On Onboarding Step 1 (or **Settings → AI Providers**), choose **OpenAI** (`gpt-4o`), **Google Gemini** (`gemini-2.5-flash`), **Anthropic**, **OpenRouter**, **DeepSeek**, or a local **Ollama / LM Studio** server, and save your API key in Windows Credential Manager.
2. **Allow screen sharing:** Accept the disclosure screen (choose Whole Screen or Private single-app mode).
3. **Switch from Dry-run to Drive mode when ready to act:** New installs default to **Dry-run** (plan-only preview). Click **Drive** in the tray popover (or **Switch to Drive Mode** on the Dry-run banner) and approve the consent prompt to let Orbit open apps, click, scroll, and type.
4. **Voice & emergency stop:** Hold `Ctrl+Space` (or hold the microphone dot in the popover) to speak. Press **`Esc` twice within 1 second** anytime to stop immediately.
   - *Note on speech transcription:* Cloud speech transcription uses `OPENAI_API_KEY` or `GEMINI_API_KEY` fallback; if you use Anthropic/DeepSeek without an OpenAI/Gemini key, either enable **Local speech** in **Settings → Voice** or type requests in the Ask box.

> **Unsigned Development Build Notice:** Release builds not yet signed with an EV/Authenticode certificate may show a Windows SmartScreen prompt on first launch; verify the SHA-256 hash against `SHA256SUMS.txt`. Never disable Windows Defender or SmartScreen globally.

## Option 2: Portable ZIP (`Orbit-0.3.0-Windows-x64-Portable.zip`)
1. Download [`Orbit-0.3.0-Windows-x64-Portable.zip`](https://github.com/trayayukticore/Orbit/releases/download/v0.3.0/Orbit-0.3.0-Windows-x64-Portable.zip) (38,794,064 bytes, SHA-256 `392f63c79252da3ac13a7e6b10e6698acd7062faf9cdd84e2d11df98b7c33d52`).
2. Right-click the ZIP → **Extract All…** into a user-writable folder (for example `%USERPROFILE%\Apps\Orbit` — keep `Orbit.exe`, `WebView2Loader.dll`, `freefall-windows.exe`, and `brain\` together).
3. Verify Microsoft Edge WebView2 Runtime is present (included by default on Windows 11 and modern Windows 10) and double-click `Orbit.exe`.

## Option 3: Windows MSI Installer (`Freefall.wxs` / Setup MSI)
When built on a system with `.NET SDK` and WiX Toolset `5.0.2`:
1. Build via `clients\windows\packaging\build-msi.ps1` and install via `msiexec /i Freefall-0.3.0-x64.msi`.
2. Setup verifies WebView2 Runtime presence, installs to `Program Files\Orbit\`, adds `bin\` to `PATH`, and creates the **Orbit** Start Menu shortcut.
3. Uninstalling removes application binaries and Start Menu entries while preserving user settings/history under `%LOCALAPPDATA%\Orbit\` unless deleted manually.
