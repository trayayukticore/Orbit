# Freefall for Windows Desktop App Architecture

`Freefall.exe` (`clients/windows-app`) is the native Windows 10/11 desktop shell
that reuses the OS-neutral core (`clients/core`), UI state/math crate
(`clients/ui-core`), Windows OS backends (`clients/windows`), and the Python
brain (`src/freefall/`).

## Process and Thread Model

- **Single instance (`Local\Freefall.Singleton`)**: secondary launches notify
  the running instance via `WM_COPYDATA` (`COPYDATA_OPEN_TAG`) to open its
  popover and exit immediately.
- **UI thread (STA)**: hidden coordinator window (`FreefallMainHiddenWindow`),
  tray icon (`Shell_NotifyIconW`, `NOTIFYICON_VERSION_4`, `TaskbarCreated`
  recovery), WebView2 chrome windows (`popover`, `settings`, `onboarding`,
  `history`, `share`), session lock/sleep handling (`WM_WTSSESSION_CHANGE`,
  `WM_POWERBROADCAST`, `OpenInputDesktop` secure-desktop check), and Raw Input
  keyboard Esc liveness monitoring (`RIDEV_INPUTSINK`).
- **Overlay thread (`overlay/window.rs`, `overlay/render.rs`)**: one
  per-monitor layered click-through window (`WS_EX_LAYERED | WS_EX_TRANSPARENT |
  WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`) backed by a
  premultiplied-alpha DirectComposition swap chain and Direct2D 1.1 / DirectWrite
  renderer locked at 96 DPI (all geometry scaled via `px = dip * dpi / 96`).
  Paces at 60 Hz during animation and sleeps down to 4 Hz when idle and
  stationary.
- **Hotkey thread (`hotkeys.rs`)**: microsecond-fast `WH_KEYBOARD_LL` +
  `WH_MOUSE_LL` loop with `HookKeyTracker`, AltGr fake-`LeftCtrl` (`0x21D`)
  filtering, CJK IME `Ctrl+Alt+Space` fallback, `KillSwitch` Esc-twice kill
  switch, and `ExtendedArbiter` pointer-tolerance takeover.
- **Session thread (`app.rs` + `clients/core/src/session.rs`)**: runs
  `Client<WsTransport>` + `WinCaptureStream` (`Windows.Graphics.Capture`, max
  4 fps, long edge 1280 px, JPEG 0.7, 256×160 `FrameGate` with 1.0 s
  heartbeat), handles `ConfirmPolicy::Ask` without blocking, and dispatches UI
  events via `mpsc` + `PostMessageW`.
- **Audio threads (`audio/capture.rs`, `audio/render.rs`, `audio/tts.rs`)**:
  WASAPI shared-mode event-driven 24 kHz mono PCM16 capture with MMCSS
  `"Audio"` + `PolyphaseResampler` fallback + blocked-mic zero-sample guard,
  paired with a 20 ms WASAPI render buffer and WinRT `SpeechSynthesizer` for
  <= 20 ms barge-in cutoff.
- **Supervised Python brain (`brain.rs`)**: child process launched with
  `CREATE_NO_WINDOW` inside a `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` Job Object
  and an explicit filtered environment block receiving API keys read strictly
  from Windows Credential Manager (`Freefall/<ENV_NAME>`).

## Security & WebView2 Hardening

- Embedded HTML/CSS/JS assets served from `https://app.freefall.local/` via
  `WebResourceRequested` (`no npm`, `no build step`).
- Strict CSP (`default-src 'none'; script-src 'self'; style-src 'self';
  img-src 'self' data:; font-src 'self'; connect-src 'none'; ...`), external
  navigations canceled, new windows blocked, browser accelerators disabled.
- Strict `{v:1, type, id, data}` IPC allowlist (`ipc.rs`).
- API keys never traverse logs, argv, `runs\`, or WebView2 responses (`redact`
  + masked suffix only).
- Own windows and overlay surfaces default to `WDA_EXCLUDEFROMCAPTURE` unless
  "Let the model see Freefall" is enabled.
