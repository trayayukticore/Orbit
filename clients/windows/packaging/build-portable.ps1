<#
.SYNOPSIS
  Build the portable Orbit Windows x64 ZIP package with bundled Python runtime.
#>
param(
  [string] $Version = "0.3.0",
  [string] $PythonHome = "",
  [string] $OutDir = ""
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$Here = $PSScriptRoot
$Root = (Resolve-Path -LiteralPath (Join-Path $Here "..\..\..")).Path
if (-not $OutDir) { $OutDir = Join-Path $Root "dist" }
$BundleName = "Orbit-$Version-Windows-x64-Portable"
$Stage = Join-Path $OutDir $BundleName
$ZipPath = Join-Path $OutDir "$BundleName.zip"

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
if (Test-Path -LiteralPath $Stage) { Remove-Item -LiteralPath $Stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $Stage "brain\python") | Out-Null

$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "clients\target" }
$RelDir = Join-Path $TargetDir "release"

Write-Host "1/4 Building release binaries (Orbit.exe, freefall-windows.exe)"
$PreviousRustFlags = $env:RUSTFLAGS
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
try {
  $env:RUSTFLAGS = "--remap-path-prefix=$Root=orbit --remap-path-prefix=$CargoHome=cargo"
  cargo build --locked --release --manifest-path (Join-Path $Root "clients\Cargo.toml") -p freefall-windows-app --bin Orbit -p freefall-windows --bin freefall-windows
  if ($LASTEXITCODE -ne 0) { throw "cargo release build failed" }
} finally {
  $env:RUSTFLAGS = $PreviousRustFlags
}

Copy-Item -LiteralPath (Join-Path $RelDir "Orbit.exe") -Destination $Stage -Force
Copy-Item -LiteralPath (Join-Path $RelDir "freefall-windows.exe") -Destination $Stage -Force
$WvLoader = Join-Path $RelDir "WebView2Loader.dll"
if (-not (Test-Path -LiteralPath $WvLoader)) {
  throw "WebView2Loader.dll not found beside release binaries in $RelDir"
}
Copy-Item -LiteralPath $WvLoader -Destination $Stage -Force

Write-Host "2/4 Bundling standalone Python runtime and freefall package"
$VenvPy = Join-Path $Root ".venv\Scripts\python.exe"
$PyExe = if ($PythonHome) {
  Join-Path $PythonHome "python.exe"
} elseif (Test-Path -LiteralPath $VenvPy) {
  $VenvPy
} else {
  (Get-Command python).Source
}
$BasePrefix = (& $PyExe -c "import sys; print(sys.base_prefix)").Trim()
$SitePackagesSrc = (Resolve-Path (Join-Path $Root ".venv\Lib\site-packages")).Path
$PyDest = Join-Path $Stage "brain\python"

Copy-Item -LiteralPath (Join-Path $BasePrefix "python.exe") -Destination $PyDest -Force
Get-ChildItem -LiteralPath $BasePrefix -Filter "python3*.dll" | ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $PyDest -Force }
$VcDll = Join-Path $BasePrefix "vcruntime140.dll"
if (Test-Path -LiteralPath $VcDll) { Copy-Item -LiteralPath $VcDll -Destination $PyDest -Force }
$Vc1 = Join-Path $BasePrefix "vcruntime140_1.dll"
if (Test-Path -LiteralPath $Vc1) { Copy-Item -LiteralPath $Vc1 -Destination $PyDest -Force }

Copy-Item -LiteralPath (Join-Path $BasePrefix "DLLs") -Destination (Join-Path $PyDest "DLLs") -Recurse -Force
$DestLib = Join-Path $PyDest "Lib"
New-Item -ItemType Directory -Force -Path $DestLib | Out-Null
$SkipStd = @("site-packages", "test", "idlelib", "tkinter", "ensurepip", "turtledemo", "__pycache__", "pydoc_data")
Get-ChildItem -LiteralPath (Join-Path $BasePrefix "Lib") | ForEach-Object {
  if ($SkipStd -notcontains $_.Name) {
    Copy-Item -LiteralPath $_.FullName -Destination $DestLib -Recurse -Force
  }
}
$DestSite = Join-Path $PyDest "Lib\site-packages"
New-Item -ItemType Directory -Force -Path $DestSite | Out-Null

# Copy pinned site-packages excluding dev/test tools and cache dirs
$SkipPkgs = @("pytest*", "_pytest*", "coverage*", "pip*", "setuptools*", "__pycache__", "a1_coverage*", "_virtualenv*", "__editable__*")
Get-ChildItem -LiteralPath $SitePackagesSrc | ForEach-Object {
  $name = $_.Name
  $skip = $false
  foreach ($pat in $SkipPkgs) { if ($name -like $pat) { $skip = $true; break } }
  if (-not $skip -and ($name -eq "pywin32.pth" -or -not $name.EndsWith(".pth"))) {
    Copy-Item -LiteralPath $_.FullName -Destination $DestSite -Recurse -Force
  }
}
Copy-Item -LiteralPath (Join-Path $Root "src\freefall") -Destination (Join-Path $DestSite "freefall") -Recurse -Force
Get-ChildItem -LiteralPath $PyDest -Recurse -Directory -Filter "__pycache__" | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue

Write-Host "3/4 Copying license, notices, and README"
Copy-Item -LiteralPath (Join-Path $Root "LICENSE") -Destination (Join-Path $Stage "LICENSE") -Force
Copy-Item -LiteralPath (Join-Path $Root "THIRD-PARTY-NOTICES.txt") -Destination (Join-Path $Stage "THIRD-PARTY-NOTICES.txt") -Force
@"
Orbit v$Version Portable for Windows x64
Powered by Traya Yukti Core
==========================================

Quick Start
-----------
1. Extract this entire folder (do not move Orbit.exe out of the folder).
2. Double-click Orbit.exe.
3. Choose Demo mode (no API key required) or configure your AI provider in
   Onboarding / Settings -> AI & Models.
4. Hold Ctrl+Space (or press and hold the mic dot in the tray popover) to
   give a voice command, or type in the Ask field.
5. Press Escape twice within 1 second at any time for Emergency Stop.

Bundled Components
------------------
- Orbit.exe & WebView2Loader.dll (native Windows tray assistant)
- freefall-windows.exe (CLI automation helper)
- brain/python/ (isolated Python 3.12 runtime + freefall brain server)

Logs & user settings live under %LOCALAPPDATA%\Orbit\ (never inside this folder).
API credentials are stored securely in Windows Credential Manager.
"@ | Set-Content -LiteralPath (Join-Path $Stage "README.txt") -Encoding UTF8

# Verify bundled Python imports cleanly in isolated mode
$BundledPy = Join-Path $PyDest "python.exe"
$ImportOut = & $BundledPy -I -B -c "import freefall, websockets, pydantic, httpx, mcp, PIL, mss, ssl, cryptography; print('BUNDLE_OK', freefall.__version__)"
if ($LASTEXITCODE -ne 0) { throw "Bundled Python verification failed" }
Write-Host $ImportOut

Write-Host "4/4 Creating ZIP archive"
if (Test-Path -LiteralPath $ZipPath) { Remove-Item -LiteralPath $ZipPath -Force }
Compress-Archive -Path "$Stage\*" -DestinationPath $ZipPath -CompressionLevel Optimal
$Hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $ZipPath).Hash.ToLowerInvariant()
"$Hash  $(Split-Path -Leaf $ZipPath)" | Set-Content -LiteralPath (Join-Path $OutDir "SHA256SUMS.txt") -Encoding UTF8
Write-Host "Built: $ZipPath"
Write-Host "SHA256: $Hash"
