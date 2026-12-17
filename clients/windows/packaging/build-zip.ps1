<#
.SYNOPSIS
  Build the Orbit Windows x64 zip: Orbit.exe + freefall-windows.exe +
  WebView2Loader.dll + bundled Python brain, in an Orbit-windows-x64 folder.

.DESCRIPTION
  Same staging as build-msi.ps1 steps 1-3 (cargo release build, standalone
  CPython checked by SHA-256, brain installed wheels-only), then zips the
  folder instead of building an MSI. Used by .github/workflows/release.yml.

.EXAMPLE
  pwsh clients/windows/packaging/build-zip.ps1 -PythonUrl <archive URL> -PythonSha256 <hex> -Version 0.2.2
#>
param(
  [Parameter(Mandatory = $true)] [string] $PythonUrl,
  [Parameter(Mandatory = $true)] [ValidatePattern('^[0-9a-fA-F]{64}$')] [string] $PythonSha256,
  [string] $Version = "0.2.2"
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$Here = $PSScriptRoot
$Root = (Resolve-Path -LiteralPath (Join-Path $Here "..\..\..")).Path
$Out = Join-Path $Here "out"
$Stage = Join-Path $Out "Orbit-windows-x64"

if (Test-Path -LiteralPath $Stage) { Remove-Item -LiteralPath $Stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $Stage "brain") | Out-Null

Write-Host "1/4 client (release)"
$CargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
$PreviousRustFlags = $env:RUSTFLAGS
try {
  $env:RUSTFLAGS = "--remap-path-prefix=$Root=freefall --remap-path-prefix=$CargoHome=cargo"
  cargo build --locked --release --manifest-path (Join-Path $Root "clients\Cargo.toml") -p freefall-windows --bin freefall-windows -p freefall-windows-app --bin Orbit
  if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally {
  $env:RUSTFLAGS = $PreviousRustFlags
}
$RelDir = Join-Path $Root "clients\target\release"
foreach ($Name in @("Orbit.exe", "freefall-windows.exe", "WebView2Loader.dll")) {
  $Src = Join-Path $RelDir $Name
  if (-not (Test-Path -LiteralPath $Src)) { throw "missing build output $Name" }
  Copy-Item -LiteralPath $Src -Destination $Stage
}

Write-Host "2/4 standalone Python, checked"
$Archive = Join-Path $Out "python.tar.gz"
Invoke-WebRequest -Uri $PythonUrl -OutFile $Archive -UseBasicParsing
$Actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $Archive).Hash
if ($Actual -ne $PythonSha256.ToUpperInvariant()) { throw "Python archive SHA-256 is $Actual, expected $PythonSha256" }
tar -xzf $Archive -C (Join-Path $Stage "brain")
if ($LASTEXITCODE -ne 0) { throw "cannot extract the Python archive" }
$Python = Join-Path $Stage "brain\python\python.exe"
if (-not (Test-Path -LiteralPath $Python)) { throw "the archive has no python\python.exe (use an install_only build)" }

Write-Host "3/4 brain and its pinned dependencies (wheels only)"
$PyDir = Join-Path $Stage "brain\python"
& $Python -I -m pip install --disable-pip-version-check --no-cache-dir --no-compile --no-warn-script-location --only-binary=:all: $Root
if ($LASTEXITCODE -ne 0) { throw "pip install of the brain failed" }
Get-ChildItem -LiteralPath (Join-Path $PyDir "Lib\site-packages") -Recurse -Filter "direct_url.json" | Remove-Item -Force
$Scripts = Join-Path $PyDir "Scripts"
if (Test-Path -LiteralPath $Scripts) { Remove-Item -LiteralPath $Scripts -Recurse -Force }
Get-ChildItem -LiteralPath $PyDir -Recurse -Directory -Filter "__pycache__" | Remove-Item -Recurse -Force
& $Python -I -B -m compileall -f -q -j 0 --invalidation-mode unchecked-hash -s $PyDir -p "brain\python" (Join-Path $PyDir "Lib")
if ($LASTEXITCODE -ne 0) { throw "compileall failed" }
& $Python -I -B -c "import freefall; print('brain version', freefall.__version__)"
if ($LASTEXITCODE -ne 0) { throw "the bundled brain does not import" }
Copy-Item -LiteralPath (Join-Path $Root "LICENSE") -Destination (Join-Path $Stage "LICENSE")

Write-Host "4/4 zip"
$Zip = Join-Path $Out "Orbit-$Version-windows-x64.zip"
if (Test-Path -LiteralPath $Zip) { Remove-Item -LiteralPath $Zip -Force }
Compress-Archive -LiteralPath $Stage -DestinationPath $Zip -CompressionLevel Optimal
$Hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $Zip).Hash
$Size = (Get-Item -LiteralPath $Zip).Length
Write-Host "built $Zip"
Write-Host "size $Size"
Write-Host "sha256 $Hash"
