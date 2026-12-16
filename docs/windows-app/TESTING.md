# Freefall for Windows Testing Guide

## OS-Neutral Tests (any host OS)

```powershell
cargo test --locked --manifest-path clients/Cargo.toml -p freefall-ui-core
cargo test --locked --manifest-path clients/Cargo.toml -p freefall-client-core --lib
cargo test --locked --manifest-path clients/Cargo.toml -p freefall-windows --lib
cargo clippy --locked --manifest-path clients/Cargo.toml --workspace --all-targets -- -D warnings
cargo check --locked --manifest-path clients/Cargo.toml --workspace --all-targets --target x86_64-pc-windows-msvc
```

## Real Windows Hardware & Visual Checks (`Freefall.exe`)

```powershell
cargo test --locked --manifest-path clients/Cargo.toml -p freefall-windows-app
cargo build --locked --manifest-path clients/Cargo.toml -p freefall-windows-app --bin Freefall

Freefall.exe --version
Freefall.exe --selftest
Freefall.exe --doctor
Freefall.exe --shots .\shots_out
```

`--doctor` probes live monitors, mixed DPI scales, cursor display, WebView2
Evergreen runtime, Credential Manager key presence (names only), loopback brain
reachability, Windows microphone consent, WASAPI capture devices, installed
`SpeechSynthesis` voices, keyboard toggle registry hotkey, CJK IME status, and a
live WGC frame capture.

`--shots <dir>` exports embedded WebView2 UI assets and renders real Direct2D +
DirectWrite overlay PNGs (`overlay-idle.png`, `overlay-listening.png`,
`overlay-working.png`, `overlay-waiting-confirm.png`, `overlay-error.png`,
`overlay-done.png`, `overlay-high-contrast.png`, `overlay-200dpi.png`).

## Live Desktop End-to-End Tests (`FREEFALL_WINDOWS_E2E=1`)

Per `.github/workflows/ci.yml`, `e2e_windows` runs one test per process because
`win::init` and `win::backends` initialize per-process COM/WGC state once:

```powershell
$env:FREEFALL_WINDOWS_E2E = "1"
$env:FREEFALL_PYTHON = (Resolve-Path ".venv\Scripts\python.exe").Path
$tests = cargo test --locked --manifest-path clients/Cargo.toml -p freefall-windows --test e2e_windows -- --list --format terse |
  ForEach-Object { if ($_ -match '^(.*): test$') { $matches[1] } }
foreach ($t in $tests) {
  cargo test --locked --manifest-path clients/Cargo.toml -p freefall-windows --test e2e_windows -- --exact $t --test-threads=1 --nocapture
}
```
