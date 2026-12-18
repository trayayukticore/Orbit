<#
.SYNOPSIS
  Build the single-file self-extracting Orbit Windows x64 installer (.exe) and verify silent install/uninstall.
#>
param(
  [string] $Version = "0.3.0",
  [string] $PythonHome = "",
  [string] $OutDir = "",
  [string] $TestDir = "",
  [switch] $SkipPortable
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$Here = $PSScriptRoot
$Root = (Resolve-Path -LiteralPath (Join-Path $Here "..\..\..")).Path
if (-not $OutDir) { $OutDir = Join-Path $Root "dist" }
if (-not $TestDir) {
  $DriveD = Get-PSDrive -Name "D" -ErrorAction SilentlyContinue
  $TestDir = if ($DriveD) { "D:\orbit-install-test" } else { Join-Path $env:TEMP "orbit-install-test" }
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$ZipName = "Orbit-$Version-Windows-x64-Portable.zip"
$ZipPath = Join-Path $OutDir $ZipName
$InstallerName = "Orbit-Setup-$Version-x64.exe"
$InstallerPath = Join-Path $OutDir $InstallerName

if (-not $SkipPortable -or -not (Test-Path -LiteralPath $ZipPath)) {
  Write-Host "1/5 Building portable ZIP archive"
  $PortableScript = Join-Path $Here "build-portable.ps1"
  & $PortableScript -Version $Version -PythonHome $PythonHome -OutDir $OutDir
  if ($LASTEXITCODE -ne 0) { throw "build-portable.ps1 failed" }
}
if (-not (Test-Path -LiteralPath $ZipPath)) {
  throw "Expected portable zip not found at $ZipPath"
}

$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "clients\target" }
$RelDir = Join-Path $TargetDir "release"
$StubExe = Join-Path $RelDir "Orbit-Setup.exe"

Write-Host "2/5 Building Orbit-Setup native stub"
$PreviousRustFlags = $env:RUSTFLAGS
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
try {
  $env:RUSTFLAGS = "--remap-path-prefix=$Root=orbit --remap-path-prefix=$CargoHome=cargo"
  cargo build --locked --release --manifest-path (Join-Path $Root "clients\Cargo.toml") -p freefall-windows-app --bin Orbit-Setup
  if ($LASTEXITCODE -ne 0) { throw "cargo release build for Orbit-Setup failed" }
} finally {
  $env:RUSTFLAGS = $PreviousRustFlags
}
if (-not (Test-Path -LiteralPath $StubExe)) {
  throw "Orbit-Setup.exe not found at $StubExe"
}

# Ensure Orbit-Setup.exe never imports WebView2Loader.dll so it runs completely standalone.
$Objdump = Get-Command objdump -ErrorAction SilentlyContinue
if ($Objdump) {
  $Imports = & $Objdump.Source -p $StubExe | Select-String -Pattern "DLL Name:"
  if ($Imports -match "WebView2Loader\.dll") {
    throw "Orbit-Setup.exe unexpectedly imports WebView2Loader.dll!"
  }
}

Write-Host "3/5 Packaging self-extracting installer ($InstallerName)"
if (Test-Path -LiteralPath $InstallerPath) { Remove-Item -LiteralPath $InstallerPath -Force }

$StubBytes = (Get-Item -LiteralPath $StubExe).Length
$ZipBytes = (Get-Item -LiteralPath $ZipPath).Length

$OutStream = [System.IO.File]::Open($InstallerPath, [System.IO.FileMode]::Create, [System.IO.FileAccess]::Write)
try {
  $InStub = [System.IO.File]::OpenRead($StubExe)
  try { $InStub.CopyTo($OutStream) } finally { $InStub.Dispose() }

  $InZip = [System.IO.File]::OpenRead($ZipPath)
  try { $InZip.CopyTo($OutStream) } finally { $InZip.Dispose() }

  $Trailer = New-Object byte[] 24
  [System.BitConverter]::GetBytes([uint64]$StubBytes).CopyTo($Trailer, 0)
  [System.BitConverter]::GetBytes([uint64]$ZipBytes).CopyTo($Trailer, 8)
  [System.Text.Encoding]::ASCII.GetBytes("ORBITSFX").CopyTo($Trailer, 16)
  $OutStream.Write($Trailer, 0, 24)
} finally {
  $OutStream.Dispose()
}

Write-Host "4/5 Generating combined SHA256SUMS.txt"
$InstHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $InstallerPath).Hash.ToLowerInvariant()
$ZipHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $ZipPath).Hash.ToLowerInvariant()
@(
  "$InstHash  $InstallerName"
  "$ZipHash  $ZipName"
) | Set-Content -LiteralPath (Join-Path $OutDir "SHA256SUMS.txt") -Encoding UTF8

Write-Host "5/5 Verifying isolated silent install + self-test + uninstall in $TestDir"
if (Test-Path -LiteralPath $TestDir) { Remove-Item -LiteralPath $TestDir -Recurse -Force }

$VerOut = & $InstallerPath --version 2>&1
if ($LASTEXITCODE -ne 0) { throw "Installer --version failed: $VerOut" }
Write-Host "  Version check: $VerOut"

$InstallProc = Start-Process -FilePath $InstallerPath -ArgumentList @("--silent", "--no-launch", "--no-shortcuts", "--dir", $TestDir) -Wait -PassThru
if ($InstallProc.ExitCode -ne 0) {
  throw "Silent installer exited with code $($InstallProc.ExitCode)"
}

$InstalledOrbit = Join-Path $TestDir "Orbit.exe"
$InstalledUninst = Join-Path $TestDir "Uninstall-Orbit.exe"
$InstalledLoader = Join-Path $TestDir "WebView2Loader.dll"
$InstalledPython = Join-Path $TestDir "brain\python\python.exe"

foreach ($Req in @($InstalledOrbit, $InstalledUninst, $InstalledLoader, $InstalledPython)) {
  if (-not (Test-Path -LiteralPath $Req)) {
    throw "Missing installed file: $Req"
  }
}

$OrbitVer = & $InstalledOrbit --version 2>&1
if ($LASTEXITCODE -ne 0) { throw "Installed Orbit.exe --version failed: $OrbitVer" }
Write-Host "  Installed Orbit.exe --version: $OrbitVer"

$SelfTestProc = Start-Process -FilePath $InstalledOrbit -ArgumentList @("--selftest") -Wait -PassThru -NoNewWindow
if ($SelfTestProc.ExitCode -ne 0) {
  throw "Installed Orbit.exe --selftest exited with code $($SelfTestProc.ExitCode)"
}
Write-Host "  Installed Orbit.exe --selftest: OK"

$PyTestOut = & $InstalledPython -I -B -c "import freefall; print(freefall.__version__)" 2>&1
if ($LASTEXITCODE -ne 0) { throw "Installed bundled python check failed: $PyTestOut" }
Write-Host "  Installed bundled python freefall: $PyTestOut"

$UninstReg = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Orbit"
if (-not (Test-Path -LiteralPath $UninstReg)) {
  throw "Uninstall registry key not created at $UninstReg"
}

$UninstProc = Start-Process -FilePath $InstalledUninst -ArgumentList @("--uninstall", "--silent", "--dir", $TestDir) -Wait -PassThru
if ($UninstProc.ExitCode -ne 0) {
  throw "Silent uninstaller exited with code $($UninstProc.ExitCode)"
}

Start-Sleep -Seconds 4
if (Test-Path -LiteralPath $UninstReg) {
  throw "Uninstall registry key still present after uninstall!"
}
if (Test-Path -LiteralPath $TestDir) {
  Remove-Item -LiteralPath $TestDir -Recurse -Force -ErrorAction SilentlyContinue
}
if (Test-Path -LiteralPath $TestDir) {
  throw "Installed directory $TestDir was not cleaned up!"
}

Write-Host "Installer built and verified cleanly:"
Write-Host "  Installer : $InstallerPath ($InstHash)"
Write-Host "  Portable  : $ZipPath ($ZipHash)"
