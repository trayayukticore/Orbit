# Orbit Privacy & Security Architecture

Powered by **Traya Yukti Core**

## Core Privacy Guarantees
1. **Explicit First-Run Disclosure:** No frame, audio chunk, or screen context leaves your PC until you review and accept the Share Disclosure (`Before Orbit starts`).
2. **Whole Screen vs. Private Mode:**
   - **Whole screen** captures only the display under your cursor when the session begins. Windows automatically displays its yellow capture border around shared targets.
   - **Private mode** (`CaptureScope::Private`) binds strictly to the chosen process (`pid + process start time`). If the target window is not found, minimized/unavailable, or a PID is reused, capture **fails closed** (`resolve_capture_target_gate`) and never falls back to whole-screen capture.
   - Another application's title or name is never reported to the AI brain (`frontmost_app` sends either the target's name or `null`).
3. **Password & Secure Field Protection:** Password and secure UIA fields (`IsPassword`) are never read, listed in element tables, overlay-drawn over, or targeted by element actions.
4. **Own Windows Hidden From Capture:** Orbit chrome windows and the companion overlay use `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` by default unless **Let the model see its drawings / Orbit** is explicitly enabled.
5. **Local Storage & Credentials:**
   - Settings (`settings.json`), task history (`history.json`), and logs (`%LOCALAPPDATA%\Orbit\logs\`) live under `%LOCALAPPDATA%\Orbit\` with current-user directory ACLs.
   - API keys live strictly in **Windows Credential Manager** and are injected only into the local brain subprocess environment. Keys are scrubbed from UI payloads and error messages (`brain_launch::redact`).
6. **Zero Telemetry & WebView2 Isolation:** Orbit collects zero analytics telemetry. Embedded UI runs under a strict `Content-Security-Policy` (`default-src 'none'; style-src 'self'; connect-src 'none'`), offline from external networks.
7. **Safety Gates & User Control:**
   - Default mode on new installs is **Dry-run** (no real input injected).
   - **Drive** mode requires explicit confirmation dialog consent, yields immediately to manual mouse/keyboard takeover (`InputArbiter`), and disables itself on elevated (Admin/UIPI) windows or the Windows secure desktop (UAC).
   - Destructive, financial, messaging, and credential actions request confirmation with timeout = deny (`ConfirmPolicy::Ask`).
   - **Emergency stop (`Esc` twice within `1.0 s`)** stops automation immediately and releases all held keys/buttons.
