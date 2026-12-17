# Orbit Installation Guide (Windows 10 / 11 x64)

Powered by **Traya Yukti Core**

## Option 1: Portable ZIP (`Orbit-0.3.0-Windows-x64-Portable.zip`)
1. Download `Orbit-0.3.0-Windows-x64-Portable.zip` and verify its SHA-256 hash against `SHA256SUMS.txt`.
2. Right-click the ZIP → **Extract All…** into a user-writable folder (for example `%USERPROFILE%\Apps\Orbit` or Desktop/Downloads — non-administrator accounts supported).
   > Important: Keep `Orbit.exe`, `WebView2Loader.dll`, `freefall-windows.exe`, and the `brain\` directory together in the same folder.
3. Verify Microsoft Edge WebView2 Runtime is installed (included by default on Windows 11 and modern Windows 10).
4. Double-click `Orbit.exe`.

> **Unsigned Development Build Notice:** Development release candidates not signed with a code-signing certificate may prompt a Windows SmartScreen notice on first launch; verify the SHA-256 checksum from `SHA256SUMS.txt` before running. Never disable Windows Defender or SmartScreen globally.

## Option 2: Windows MSI Installer (`Freefall.wxs` / Setup MSI)
When built on a system with `.NET SDK` and WiX Toolset `5.0.2`:
1. Run the MSI installer as administrator or deploy via `msiexec /i Freefall-0.3.0-x64.msi`.
2. Setup verifies WebView2 Runtime presence, installs to `Program Files\Orbit\`, adds `bin\` to `PATH`, and creates the **Orbit** Start Menu shortcut.
3. Uninstalling removes application binaries and Start Menu entries while preserving user settings/history under `%LOCALAPPDATA%\Orbit\` unless deleted manually.
