# Orbit v0.3.0 — Performance Report (`PERFORMANCE_REPORT.md`)

All measurements below were captured directly on Windows 11 x64 (`10.0.26300.0`, 1536×864 primary display, MinGW/Rust `--release --locked` LTO-stripped binaries).

## Measured Benchmarks

| Metric / Operation | Measured Value | How Measured |
|---|---|---|
| `Orbit.exe` release binary size | **2,553,344 bytes** (~2.44 MB) | `Get-ChildItem D:\ft\release\Orbit.exe` |
| `freefall-windows.exe` release binary size | **1,056,768 bytes** (~1.01 MB) | `Get-ChildItem D:\ft\release\freefall-windows.exe` |
| `Orbit-0.3.0-Windows-x64-Portable.zip` archive size | **38,770,124 bytes** (~36.97 MB) | `Get-Item D:\orbit-dist\Orbit-0.3.0-Windows-x64-Portable.zip` |
| `Orbit.exe --version` wall time | **360.9 ms** | `Measure-Command` (first cold launch from portable folder) |
| `Orbit.exe --selftest` wall time | **73.8 ms** | `Measure-Command` (5 core safety/protocol self-checks) |
| `Orbit.exe --doctor` wall time (including WGC frame capture + WASAPI + UIA/TTS + WebView2 probe) | **934.8 ms** | `Measure-Command` (real hardware probes on host) |
| `Orbit.exe --shots` render time (8 Direct2D PNG overlays + UI exports) | **525.7 ms** | `Measure-Command` (software/hardware Direct2D target export) |
| Bundled Python brain (`python.exe -B -m freefall.cli serve --provider fake:demo`) TCP readiness latency | **2,228 ms** | Stopwatch from `Start-Process` to loopback port ready |
| Bundled Python brain idle working set memory | **39.9 MB** (`WorkingSet64`) | Process `WorkingSet64` after WS port open |
| Local capture JPEG frame payload (`1536×864` @ quality 0.7) | **82,561 bytes** (~80.6 KB) | Real WGC grab via `Orbit.exe --doctor` |

## Architectural Efficiency & Safety Notes
- **Off-UI-Thread Async Worker:** Network checks (WinHTTP timeouts 3–6 s), local model discovery, update manifest verification, and 15 s brain readiness polling execute on `orbit-bg` rather than blocking the Win32/WebView2 STA UI thread (`ISSUE 03`).
- **60 Hz -> 4 Hz Idle Overlay Pacing:** `overlay::hit::IdlePacer` drops render refresh from 60 Hz to 4 Hz when the companion settles and cursor/events are idle (verified by `idle_pacer_drops_to_4hz_after_idle_settle_and_wakes_on_move`).
- **Unmeasured Long-Running Telemetry:** Multi-hour continuous soak CPU/GPU profiling (`>1 hr` live desktop session with continuous WGC + WASAPI streaming) was not executed interactively on this workstation; unit soak (`soak_task_loop_preserves_bounds_and_safety_invariants`) verified bounded in-memory behavior over synthetic ticks.
