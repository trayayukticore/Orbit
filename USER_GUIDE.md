# Orbit User Guide (Windows)

Powered by **Traya Yukti Core**
Tagline: **Your voice. Your desktop. Your Orbit.**

## Getting Started
1. **Launch Orbit:** Run `Orbit.exe`. A tray icon appears in your Windows notification area.
2. **Onboarding:**
   - **Step 1 (Model Setup):** Paste an API key for your chosen cloud provider, choose a Local AI endpoint (`Ollama`, `LM Studio`), or click **Try Demo (no key)** to explore offline.
   - **Step 2 (Disclosure):** Review exactly what Orbit shares (`Whole screen` or `Private mode` bound to a single app) before accepting.
   - **Step 3 (Safety & Capture Check):** Test your Emergency Stop (`Esc` twice within `1.0 s`) and run a local frame capture self-check.
   - **Step 4 (Voice):** Review your push-to-talk hotkey (`Ctrl+Space`, or `Ctrl+Alt+Space` when a CJK IME is active) and optional spoken replies.
   - **Step 5 (Practice):** Run the scripted preview before controlling real apps.

## Daily Workflow
- **Open Dashboard Popover:** Left-click the Orbit tray icon or press `Ctrl+Shift+Space`.
- **Speak a Command:** Hold `Ctrl+Space` (or press and hold the mic circle inside the popover) and release when finished. Press `Esc` while holding to cancel without sending audio.
- **Type a Command:** Type into the **Ask Orbit to do something** box and press `Enter`.
- **Switch Modes:**
  - **Dry-run (default):** Plans actions safely without clicking or typing.
  - **Guide:** Draws arrows, boxes, numbered steps, and explanatory cards on screen without taking control.
  - **Background:** Uses Windows UI Automation inside your chosen app without stealing your pointer.
  - **Drive:** Requires explicit opt-in consent in Settings and uses your mouse/keyboard; any manual input immediately pauses Drive (`takeover`).

## Floating Companion & Robot Mode
Toggle **Show the companion** and **Orbit robot companion** under **Settings → General**. When active, Orbit renders its small floating companion over your workspace (`Idle`, `Listening`, `Thinking`, `Working`, `Waiting`, `Paused`, `Error`, `Done`) and a hover-pausing **Confirmation Pill** whenever a risky action asks for **Cancel** or **Now**.
