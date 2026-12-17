# Orbit v0.3.0 Release Notes (`RELEASE_NOTES.md`)

**Product:** Orbit (`Orbit.exe` for Windows x64)  
**Version:** `0.3.0` (Release Candidate — Unsigned Portable Build)  
**Organization:** Traya Yukti Core  
**Tagline:** *Your voice. Your desktop. Your Orbit.*

## What Is New in v0.3.0

### Reliability & Security Fixes
- **Pre-Save API Key Verification:** Cloud provider credentials and endpoints are now validated off the UI thread via WinHTTP *before* overwriting any existing key in Windows Credential Manager (`ISSUE 01` & `02`).
- **Non-Blocking UI Architecture:** Network validation, local model probing, update checks, and 15 s Python brain startup polling run on an asynchronous background worker (`orbit-bg`) with generation cancellation tokens (`ISSUE 03`, `10`).
- **Fail-Closed Private Mode:** Selecting Private Mode without an active target application now blocks capture with a clear message instead of silently falling back to full-screen capture (`ISSUE 04`).
- **Fixed Voice Push-to-Talk & Stream Completion:** Added real `pointerdown`/`pointerup` hold recording on the UI microphone button (`ISSUE 06`) and eliminated duplicate `input.audio.end` events (`ISSUE 07`).
- **Synchronized Speed Settings:** Fixed mismatches between numeric `speed` slider values and named `cursor_speed` overlay presets (`ISSUE 09`).

### Orbit UI/UX & Robot Companion
- **Zero-Inline-Style Strict CSP UI (`ISSUE 08`):** Removed all `<style>` blocks and inline `style` attributes across WebView2 HTML and JS while enforcing `style-src 'self'`.
- **Orbit Obsidian Dark & Clean Light Themes:** Updated surfaces (`#08090B`, `#111318`, `#181B21`) and Orbit accents (`#00E676`, `#FFD600`, `#FF6500`, `#FF1744`).
- **14 API State Diagnostics & Capability Matrix:** Added live capability pills (`Text`, `Vision`, `Streaming`, `Structured`, `Tools`, `Local`), show/hide key controls, Connection Check, Local AI server detection (Ollama / LM Studio / OpenAI-compatible), and a dedicated Diagnostics settings tab.
- **Orbit Robot Companion:** Added Direct2D robot companion mode (white chassis, black visor, green state eyes, tilted green-to-orange orbital ring, golden 4-point star), toggleable in Settings.

## Portable Distribution
- `Orbit-0.3.0-Windows-x64-Portable.zip` (`38,770,124` bytes, SHA-256 `32a46acd2a580274b0433894380e1492fd01bd041f6c1e023cac7ec81b94db5d`).
- Powered by Traya Yukti Core; MIT License & upstream Freefall notices preserved in `LICENSE` and `THIRD-PARTY-NOTICES.txt`.
