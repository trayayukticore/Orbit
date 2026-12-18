<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/orbit-logo-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/orbit-logo-light.png">
    <img src="assets/orbit-logo-light.png" alt="Orbit — Powered by Traya Yukti Core" width="380">
  </picture>
</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Powered%20by-Traya%20Yukti%20Core-ff6233?style=for-the-badge" alt="Powered by Traya Yukti Core">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=for-the-badge" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/Windows%20%7C%20macOS%20%7C%20Linux-0E1222?style=for-the-badge" alt="Windows, macOS, and Linux">
</p>

<p align="center"><b>Orbit — Powered by Traya Yukti Core. Open-source voice &amp; screen AI desktop agent. Talk, it clicks.</b></p>

<p align="center">
  <img src="assets/orbit-demo.gif" alt="Orbit in motion: you say what you want, and the Orbit companion flies to the right spot on screen and completes it." width="440">
</p>

**Orbit** (powered by **Traya Yukti Core**) is an open-source voice and screen agent for **Windows 10/11 (`Orbit.exe`)**, **macOS 14+**, and **Linux** that works with any AI model: OpenAI, Anthropic, Google Gemini, OpenRouter, or a local model running on your own machine. It streams your screen and your voice, starts acting while you are still talking, and delegates quick yes/no checks to a fast decision model so the planner focuses cleanly on execution.

---

## Install

### Windows 10 / 11 (x64) — Direct `.exe` Installer (Recommended)

**[Download Orbit-Setup-0.3.0-x64.exe (39.3 MB)](https://github.com/trayayukticore/Orbit/releases/download/v0.3.0/Orbit-Setup-0.3.0-x64.exe)** · ([Portable ZIP](https://github.com/trayayukticore/Orbit/releases/download/v0.3.0/Orbit-0.3.0-Windows-x64-Portable.zip) · [SHA256SUMS.txt](https://github.com/trayayukticore/Orbit/releases/download/v0.3.0/SHA256SUMS.txt))

1. Double-click `Orbit-Setup-0.3.0-x64.exe` — no Python, Rust, or administrator rights required. It installs Orbit per-user into `%LOCALAPPDATA%\Programs\Orbit`, adds Desktop & Start Menu shortcuts plus Add/Remove Programs uninstaller, and launches Orbit automatically.
2. In Onboarding (or **Settings → AI Providers**), paste an API key for **OpenAI** (`gpt-4o`), **Google Gemini** (`gemini-2.5-flash`), **Anthropic**, **OpenRouter**, or **DeepSeek** (stored in Windows Credential Manager) — or connect a local **Ollama / LM Studio** server. *(No key yet? Choose **Demo** for an offline scripted preview.)*
3. **To click, open apps, and type on your real desktop:** switch from **Dry-run** to **Drive** mode in the tray popover (or click **Switch to Drive Mode** on the Dry-run banner). Hold **`Ctrl+Space`** (or press and hold the mic button) to speak, and press **`Esc` twice within 1 second** anytime for emergency stop.

Or build from source (requires Rust `1.85+`, Python `3.11+` or [uv](https://docs.astral.sh/uv/), and Microsoft Edge WebView2 Runtime — preinstalled on Windows 11):

```powershell
git clone https://github.com/trayayukticore/Orbit && cd Orbit
cargo build --locked --manifest-path clients/Cargo.toml -p freefall-windows-app --bin Orbit
```

To package the standalone single-file `.exe` installer and portable ZIP locally, run `clients\windows\packaging\build-installer.ps1`. See [INSTALLATION.md](INSTALLATION.md), [clients/windows/README.md](clients/windows/README.md), and [docs/windows-app/TESTING.md](docs/windows-app/TESTING.md).

### macOS 14+ & Source Setup

From source (needs Command Line Tools via `xcode-select --install`, and Python 3.11+ or [uv](https://docs.astral.sh/uv/)):

```bash
git clone https://github.com/trayayukticore/Orbit && cd Orbit
make app                      # Python brain in .venv + desktop app, one command
```

On first launch, **Orbit** starts its own local brain (`127.0.0.1:8765`). Onboarding guides you through permissions, provider & model selection (storing keys strictly in **Windows Credential Manager** on Windows or login Keychain on macOS), data-sharing disclosure before any frame leaves your device, and a **Dry-run** tour: Orbit shows where it would act without clicking anything. No API key yet? Pick **Demo**, a scripted model that runs locally with zero network access.

```bash
make demo                     # scripted dry run, no API key needed
make doctor                   # inspects permissions, keys, captures, and model connectivity
```

## How Orbit works

<p align="center">
  <img src="assets/orbit-feature-how-it-works.png" alt="How Orbit works: the screen stream and voice feed a planner model that writes one command per line, a fast decision model answers quick questions, each line passes a safety gate and goes to the executor, and fresh frames flow back. Esc twice stops everything.">
</p>

```mermaid
flowchart LR
    S[Screen stream<br/>change-gated, timestamped] --> P
    V[Voice<br/>partial transcripts] --> D
    D{Decision model<br/>for me? done? risky?} --> P
    P[Planner model<br/>one command per line] -->|each line as it is written| G
    D --> G
    G[Safety gate<br/>rules, risk, confirmation] --> E[Executor<br/>mouse and keyboard]
    E --> M[Your Desktop]
    M -->|fresh frames| S
    U[You: Esc twice,<br/>mouse or keyboard] -.->|stop or pause| E
```

## Features

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/orbit-readme-hero-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/orbit-readme-hero-light.png">
    <img src="assets/orbit-readme-hero-light.png" alt="Talk, it clicks. A spoken request, &quot;Find Jev in Directory&quot;, and the Orbit companion moving to the search field.">
  </picture>
</p>

- **Native Windows Tray App (`Orbit.exe`) & macOS Menu-Bar App.** Push-to-talk (hold `Ctrl+Space` on Windows / `⌃Space` on macOS), a Direct2D/DirectComposition companion overlay that shows where Orbit is about to act, WebView2 chrome (`connect-src 'none'`), and four safe modes: **Dry-run**, **Background**, **Drive**, and **Guide**.
- **Spoken replies, off by default.** Answers are written on screen. Enable Speak replies in Settings > Voice to use offline Windows `SpeechSynthesizer` voices (no key, no network) or optional OpenAI voice output with instant barge-in.
- **Any model.** Pick OpenAI, Anthropic, Gemini, OpenRouter, DeepSeek, Ollama, LM Studio, vLLM, or your ChatGPT plan (via Codex CLI). No heavy vendor SDKs; thin HTTP adapters.
- **Continuous change-gated capture.** Windows.Graphics.Capture / ScreenCaptureKit downscales frames cleanly and sends changed regions + heartbeat frames. Use **Private mode** to lock capture to one app's windows (masking everything else black).
- **Local voice option.** Voice transcription can stay strictly on loopback (`127.0.0.1` via local Whisper / Parakeet / Canary) with no cloud audio transfer.
- **Instant local commands.** Requests like `"scroll down"`, `"next tab"`, `"zoom in"`, `"click"`, and `"type hello"` dispatch in ~1 ms without a model round-trip through the same safety gate.
- **Fast decision model & Live mode (preview).** Structured decision checks and optional realtime voice/screen streaming through OpenAI Realtime or Gemini Live.
- **MCP server (`mcp`).** Let external coding agents (Claude Code, Codex, Cursor) observe screens and dispatch gated actions.
- **Safe by default.** New installs default to **Dry-run**. Pressing **Esc twice** within 1.0 s immediately halts all tasks and releases held inputs across every mode.

## Desktop App Preview & Safety Modes

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/orbit-app-popover-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="assets/orbit-app-popover-light.png">
    <img src="assets/orbit-app-popover-light.png" alt="Orbit popover showing push-to-talk shortcut, Dry-run/Background/Drive mode switcher, and active step progress." width="360">
  </picture>
  <img src="assets/orbit-app-onboarding-light.png" alt="Orbit onboarding: model & API key setup with local Credential Manager security." width="440">
</p>

<p align="center">
  <img src="assets/orbit-feature-modes.png" alt="Orbit execution modes: Dry-run (plans without clicking), Background (acts inside the target app while your pointer stays put), and Drive (uses your mouse and keyboard with instant takeover). Esc twice stops everything.">
</p>

| Mode | What it does | Your pointer | When you touch mouse or keyboard |
|---|---|---|---|
| **Dry-run** (default on new install) | Plans actions and animates Orbit at the target without posting input | Untouched | Stops the current request |
| **Background** | Acts inside the target app via UI Automation / Accessibility (`SendMessage`), leaving other apps unfocused | Never moves | Keep working elsewhere uninterrupted |
| **Drive** | Uses real mouse and keyboard input (explicit opt-in in Settings > Safety) | Moves | Instant user takeover (`InputArbiter`), releases held keys |
| **Guide** | Explains steps and draws visual annotations (boxes, arrows, badges, answer cards) without clicking or typing | Never moves | Follow along interactively; one `Esc` clears drawings |

Actions that send messages, delete data, pay, or enter credentials pause for explicit confirmation with a countdown pill:

<p align="center">
  <img src="assets/orbit-app-confirm-light.png" alt="Orbit confirmation pill over a window: Press Search in 30 s with Cancel and Now buttons." width="600">
</p>

The on-screen companion communicates Orbit's live state at a glance:

<p align="center">
  <img src="assets/orbit-app-states-dark.png" alt="Orbit companion in seven states: Idle, Listening, Thinking, Working, Paused, Error, and Done.">
</p>

## Orbit Compared

<p align="center">
  <img src="assets/orbit-feature-compare.png" alt="Orbit compared on open source license, model flexibility, cross-platform support (Windows, macOS, Linux), and zero subscription markup.">
</p>

| | **Orbit** (Traya Yukti Core) | OpenAI Skydive | HeyClicky |
|---|---|---|---|
| **Open source** | Yes, MIT | No | No |
| **Models** | Any: OpenAI, Anthropic, Gemini, OpenRouter, DeepSeek, local | OpenAI only | Vendor-selected |
| **Platforms** | Windows (`Orbit.exe`), macOS, Linux | macOS | macOS & Windows |
| **Price** | Free, pay only your own model usage | High subscription plans | Paid plans |

## Command Grammar & MCP

Supported streamed lines include:

```text
move X Y            click X Y [left|right|middle] [xN]     double X Y
drag X1 Y1 X2 Y2    scroll X Y DX DY                        type "text"
press KEY[+KEY]     hold KEY | release KEY                  wait MS
press #N            type #N "text"      focus #N             (accessibility element N)
open "App"          say "short reply"   done "summary"
point X Y ["label"] circle X Y R        arrow X1 Y1 X2 Y2   highlight X Y W H   clear
```

## Security, Privacy & Telemetry

- **No telemetry.** Run logs (`runs/`) and local settings stay solely under `%LOCALAPPDATA%\Orbit` (Windows) / local app support folders with current-user ACLs.
- **Credential isolation.** API keys are saved in Windows Credential Manager (`Orbit/<ENV_NAME>`) or system Keychain, passed strictly to the supervised local brain process environment, and automatically scrubbed from errors and logs.
- **Password & secure field protection.** Password fields are excluded from UI Automation inspection, element lists, and on-screen drawing overlays.
- **Disclosure & consent.** Nothing leaves your computer until you review and accept the disclosure screen covering the exact active provider(s).
- **WebView2 lockdown.** All Orbit UI windows run local embedded assets over `https://app.freefall.local/` with `CSP connect-src 'none'`.

Report security issues via [SECURITY.md](SECURITY.md).

## Documentation & Architecture

- [docs/windows-app/ARCHITECTURE.md](docs/windows-app/ARCHITECTURE.md) — Windows process/thread architecture (`Orbit.exe`)
- [docs/windows-app/DECISIONS.md](docs/windows-app/DECISIONS.md) — Design decisions & platform trade-offs
- [docs/windows-app/TESTING.md](docs/windows-app/TESTING.md) — Automated suites, Win32 E2E, and verification diagnostics (`--doctor`, `--selftest`, `--shots`)
- [docs/windows-app/READINESS_REPORT.md](docs/windows-app/READINESS_REPORT.md) — Windows release readiness matrix

## License

MIT — see [LICENSE](LICENSE). Built and maintained under **Orbit** (**Powered by Traya Yukti Core**).
