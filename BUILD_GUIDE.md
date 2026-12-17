# Orbit Reproducible Build Guide (Windows x64)

Powered by **Traya Yukti Core**

## Prerequisites
- **OS:** Windows 10 (build 19041+) or Windows 11 x64
- **Rust:** `1.98.1` (`rust-toolchain.toml` / pinned CI version) with `x86_64-pc-windows-gnu` (MinGW64 GCC + `windres` tested) or MSVC build tools + Windows SDK (`x86_64-pc-windows-msvc` checked)
- **Python:** `3.12` (`.venv` isolated environment)
- **Git** (`sh.exe` in `C:\Program Files\Git\bin` on `PATH` for shell tests)
- **Microsoft Edge WebView2 Runtime** (Evergreen, preinstalled on Windows 11)
- **Optional for MSI:** `.NET SDK` + WiX Toolset `5.0.2` (required to compile `Freefall.wxs` into `.msi`)

## 1. Python Environment Setup
```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install --upgrade pip
.\.venv\Scripts\python.exe -m pip install -e ".[dev]"
```

## 2. Rust Verification (Pinned `--locked`)
```powershell
cargo fmt --manifest-path clients/Cargo.toml --all -- --check
cargo clippy --locked --manifest-path clients/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --locked --manifest-path clients/Cargo.toml --workspace
```

### Windows Native E2E (Single-Process Per Test)
```powershell
$env:FREEFALL_PYTHON = (Resolve-Path ".venv\Scripts\python.exe").Path
$env:FREEFALL_WINDOWS_E2E = "1"
foreach ($t in @(
  "drive_holds_are_tracked_released_and_kept_on_the_target",
  "private_background_session_types_and_presses_through_ui_automation",
  "the_hooks_see_the_users_escape_twice_and_ignore_the_agents",
  "full_screen_capture_sends_the_primary_display"
)) {
  cargo test --locked --manifest-path clients/Cargo.toml -p freefall-windows --test e2e_windows -- --exact $t --test-threads=1 --nocapture
}
```

## 3. Release Binaries & Portable ZIP
```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File clients\windows\packaging\build-portable.ps1 -Version "0.3.0"
```
This builds `Orbit.exe` + `freefall-windows.exe` in `--release --locked`, bundles the isolated Python 3.12 runtime + `freefall` package + `LICENSE` + `THIRD-PARTY-NOTICES.txt` + `README.txt`, verifies isolated imports, and writes:
- `dist/Orbit-0.3.0-Windows-x64-Portable.zip`
- `dist/SHA256SUMS.txt`

## 4. Windows MSI Installer (When .NET SDK + WiX 5.0.2 Are Available)
```powershell
pwsh clients/windows/packaging/build-msi.ps1 -PythonUrl <standalone-python-url> -PythonSha256 <sha256> -Version "0.3.0"
```
