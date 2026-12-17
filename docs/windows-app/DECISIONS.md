# Freefall for Windows Desktop App — Architecture & Engineering Decisions

This document records deviations between the master build specification and the repository ground truth, plus engineering and environment decisions made during implementation.

---

## P0 Recon: Repository Ground Truth vs. Specification

1. **Default mode on fresh install (`dry-run` vs `background`)**
   - **Repo:** `protocol/freefall-protocol.v1.json` declares `"x-default-mode": "dry-run"`; `clients/core/src/session.rs` (`ClientConfig::new`) and `clients/core/src/runner.rs` default to `Mode::DryRun`. However, the macOS app (`app/Sources/FreefallApp/AppState.swift:366`) defaults to `.background`.
   - **Spec:** Section 3 Invariant 1 requires "**Dry-run is the default** mode for any new install and any CLI."
   - **Decision:** Keep `Mode::DryRun` as the default for new Windows desktop app installs, honoring Protocol v1 and Invariant 1.

2. **Bundled Python flags (`-I -B -u`)**
   - **Repo:** `app/Sources/FreefallCore/BrainLaunch.swift:191` launches the bundled interpreter with `["-I", "-B", "-u"]` (isolated from `PYTHON*` env vars and user site-packages, no `.pyc` writes, unbuffered output), and `clients/windows/packaging/build-msi.ps1:80` tests with `-I -B`.
   - **Spec:** Section 6.2 mentions `brain\python\python.exe -B -m freefall.cli serve ...`.
   - **Decision:** Use `["-I", "-B", "-u"]` for the bundled interpreter on Windows (matching `BrainLaunch.swift` and `build-msi.ps1`), and `["-B", "-u"]` for non-bundled / venv Python.

3. **Frame `max_edge` (1280 vs 1920)**
   - **Repo:** `clients/windows/src/frame.rs` sets `MAX_WIDTH = 1920` for the headless CLI; `app/Sources/FreefallClient/Capture.swift:34` uses `maxEdge = 1280`, `maxFPS = 4`, `jpegQuality = 0.7`, `heartbeat = 1.0`.
   - **Decision:** Preserve `frame::MAX_WIDTH = 1920` in `freefall-windows` so existing headless tests stay unchanged, and parameterize downscaling so `freefall-windows-app` uses `max_edge = 1280` matching `Capture.swift` and Section 6.4.

4. **Update manifest schema (`publisher` field in `src/freefall/update.py`)**
   - **Repo:** `src/freefall/update.py:74` already defines `ASSET_KEYS["windows-x64"] = {"name", "sha256", "size", "publisher"}`.
   - **Spec:** Section 6.12 refers to a pinned subject/thumbprint and `unsigned: true`.
   - **Decision:** Align Phase 6 updater verification with `update.py`'s existing `publisher` field (checking `WinVerifyTrust` + certificate subject/publisher match when `publisher` is set, and only allowing unsigned builds when `publisher` is absent/empty and the user explicitly confirms).

5. **Provider defaults & Live provider defaults**
   - **Repo ground truth (`app/Sources/FreefallCore/BrainLaunch.swift` & `Protocol.swift`):**
     - `OpenRouter`: `openrouter` / `OPENROUTER_API_KEY` / `nvidia/nemotron-3.5-super-vl:free`
     - `OpenAI`: `openai` / `OPENAI_API_KEY` / `gpt-6-luna`
     - `Anthropic`: `anthropic` / `ANTHROPIC_API_KEY` / `claude-haiku-5-5`
     - `Gemini`: `gemini` / `GEMINI_API_KEY` / `gemini-3.1-flash-lite`
     - `DeepSeek`: `deepseek` / `DEEPSEEK_API_KEY` / `deepseek-flash`
     - `Local`: `ollama` / `None` / `qwen2.5vl:7b`
     - `ChatGPT plan`: `chatgpt` / `None` / `default`
     - `Demo`: `fake` / `None` / `demo`
     - `LiveProviders.appDefault`: `"gemini-live:gemini-4-live"`

6. **Build & test environment on this Windows 11 x64 host**
   - **OS:** Windows 11 (`10.0.26300.0`, x64), non-elevated (`asInvoker`).
   - **Python:** `.venv` created via `uv` with CPython 3.12.13 (`uv pip install -e ".[dev]"`). `tests/test_install_script.py` requires `sh` on `PATH` (from `C:\Program Files\Git\bin`).
   - **Rust:** Pinned `1.98.1` installed via `rustup` with `x86_64-pc-windows-gnu` (linking via preinstalled WinLibs MinGW64 `gcc`) and `x86_64-pc-windows-msvc` target (for `make check-windows` / CI parity). Visual Studio / MSVC Build Tools (`cl.exe`, `link.exe`) and Windows Kits are not installed on this host; all MSVC target verification uses `cargo check --target x86_64-pc-windows-msvc`, while native test execution on this host uses `x86_64-pc-windows-gnu`. `CARGO_HOME=D:\cargo` and `CARGO_TARGET_DIR=D:\ft` are used to keep build artifacts off `C:` (low free space) and under the 260-char path limit.
   - **Git:** The workspace directory is an extracted archive without a local `.git` repository (`C:\Users\deept` contains an unrelated `.git`), so changes are tracked by phase and verified in-tree without mutating parent-directory git state.

## P0 Gap List (Baseline -> Feature-Equivalent Windows Desktop App)

1. **`clients/core` (Core v2):** Currently synchronous, blocking, headless (`ConfirmPolicy::{Deny, Approve}`, one-shot `capture_once()`, no `UiSink`/`UiCommand`, partial `SessionCreate`/`ClientState` fields, missing `draw`/`voice.out`/`live` event handling).
2. **`clients/ui-core` (New crate):** Missing OS-neutral companion (`buddy`, `flight`), `draw` parser/geometry/board, Windows `shortcuts`, `onboarding` flow, `settings`, `disclosure`, `arbiter_ext` (PointerTolerance + TalkHold + AltGr), `gate` (256x160 FrameGate), `audio` (RMS/dBFS, 24 kHz chunker, Kaiser polyphase resampler), and `theme` (`tokens.css` emitter).
3. **`clients/windows`:** Missing continuous WGC `CaptureStream` (dirty-region + 4 fps cap + 1.0 s heartbeat + GPU box-filter downscale + `WDA_EXCLUDEFROMCAPTURE` option), raw-input Esc liveness probe, and `doctor` diagnostics.
4. **`clients/windows-app` (`Freefall.exe`):** Missing tray shell, single-instance mutex, popover/settings/onboarding/history WebView2 UI (CSP `connect-src 'none'`, custom virtual origin), Direct2D/DirectComposition multi-monitor per-DPI overlay + Draw layer, WASAPI mic capture & spoken replies (`SpeechSynthesizer` + OpenAI cloud TTS), Credential Manager secrets, Job Object brain supervisor, Drive consent & takeover wiring, Authenticode/SHA-256 updater, and Live mode.
5. **Packaging & CI:** `Freefall.wxs` / `build-msi.ps1` lack `Freefall.exe`, Start Menu shortcut, WebView2 Evergreen bootstrapper check, uninstall data/Credential Manager cleanup prompt; `ci.yml` / `release.yml` lack `windows-app` build & MSI asset updates.

---

## P1 & P2 Decisions

7. **Exact pinned WebView2 crate (`webview2-com =0.39.1`, `webview2-com-sys =0.39.1`, `webview2-com-macros =0.8.1`)**
   - **Reason:** Needed for the WebView2 COM shell (Section 4.4 explicitly permits `webview2-com` + `-sys`). Version `0.39.1` is MIT-licensed (compatible with `clients/deny.toml`), matches our pinned `windows =0.62.2`, and supports both `x86_64-pc-windows-msvc` (static `WebView2LoaderStatic.lib`) and `x86_64-pc-windows-gnu` (import library `WebView2Loader.dll.lib`).
   - **MSRV note:** In `clients/ui-core`, avoided `usize::is_multiple_of` (stabilized in Rust 1.87) to keep `rust-version = "1.85"` clean under Clippy.

8. **GPU Downscale vs Box-filter fallback in `WinCaptureStream`**
   - **Reason:** While D3D11 staging readback + `frame::downscale_long_edge(1280)` box filter is reliable across every GPU/WARP/headless adapter and maintains exact area averaging without aliasing, a D3D11 mip-chain / compute path can layer on top cleanly later inside `D3d::read` without changing `WinCaptureStream`'s contract or `FrameGate` math.

9. **MinGW (`x86_64-pc-windows-gnu`) vs MSVC (`x86_64-pc-windows-msvc`) manifest & WebView2Loader handling**
   - **Reason:** On `x86_64-pc-windows-gnu`, `webview2-com-sys` dynamically links `WebView2Loader.dll` (copied into `OUT_DIR/<arch>/WebView2Loader.dll` by its build script), so `clients/windows-app/build.rs` copies `WebView2Loader.dll` beside the built target binary for local GNU runs while MSVC CI release builds statically link `WebView2LoaderStatic.lib`. Application manifest embedding works on MSVC (`/MANIFEST:EMBED`) and via COFF resource / runtime `SetProcessDpiAwarenessContext` on GNU.

10. **Overlay rendering via D3D11 + Direct2D 1.1 + DirectComposition (with WARP fallback)**
    - **Reason:** Using `DCompositionCreateDevice` + `DXGI_ALPHA_MODE_PREMULTIPLIED` swap chain (`DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL`, latency waitable object) with D2D1 locked at 96 DPI and all DIPs scaled by `dpi / 96` delivers per-pixel alpha, mixed-DPI sharpness, and 60 Hz / 4 Hz idle sleep, while allowing D3D11 WARP offscreen fallback for `--shots <dir>` PNG generation on headless VMs.

11. **Single-process-per-test constraint on `e2e_windows`**
    - **Honesty observation (Windows 11 desktop):** Running `e2e_windows` inside one process causes `STATUS_ACCESS_VIOLATION` (`0xc0000005`) on subsequent tests after COM MTA/WGC state drops from an earlier test thread, matching the comment already in `.github/workflows/ci.yml` ("One process per test, as the client runs..."). When run 1 test per process (`--exact <test> --test-threads=1`), `drive_holds_are_tracked_released_and_kept_on_the_target`, `full_screen_capture_sends_the_primary_display`, and `private_background_session_types_and_presses_through_ui_automation` pass on this desktop (including zero `GetCursorPos` delta and unchanged foreground window). `the_hooks_see_the_users_escape_twice_and_ignore_the_agents` requires an idle non-elevated foreground window during its 200 ms `SendInput` capture window (`[Ignore, Ignore, Ignore, Ignore, Interrupt]` occurred when live pointer activity arrived mid-test).

12. **Zero-JS/Zero-npm WebView2 Assets & Pure-Rust SHA-256 + `WinVerifyTrust`**
    - **Reason:** `Orbit.exe` embeds static HTML/CSS/JS via `include_bytes!`, computes `tokens.css` from `freefall-ui-core::theme::tokens_css()`, checks update MSI digests using a dependency-free FIPS 180-4 SHA-256 implementation, and calls Win32 `WinVerifyTrust` directly (`WTD_UI_NONE`) without adding extra crates to `Cargo.lock`.

13. **Windows Desktop Rebrand to Orbit (`Orbit.exe` & Orbit Logo)**
    - **Reason:** Per owner direction, the Windows desktop binary, window titles, Start Menu shortcut, Credential Manager/data folders (`Orbit/<ENV_NAME>`, `%LOCALAPPDATA%\Orbit`), tray emblem (`orbit-tray-32.bgra` + status badge dot), EXE/window icon resource (`assets/orbit.ico` compiled via `windres`/`rc.exe`), and WebView2 header/branding (`assets/orbit-logo.png`) are branded **Orbit**. Internal protocol v1 (`protocol/freefall-protocol.v1.json`), Python brain module (`freefall.cli`), workspace crate package names (`freefall-*`), and headless CLI (`freefall-windows.exe`) remain unchanged to preserve wire protocol compatibility and existing test harnesses.
