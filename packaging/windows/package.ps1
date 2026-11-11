<#
.SYNOPSIS
  Build, sign and package UbotCAD for Windows.

.DESCRIPTION
  Produces, in $env:DIST (default: dist/release):
    UbotCAD-<version>-windows-<arch>.msi            per-machine installer (WiX v5), Vietnamese wizard
    UbotCAD-<version>-windows-<arch>-portable.zip   UbotCAD.exe
  With -Culture en-US the MSI has the English wizard and is named UbotCAD-<version>-windows-<arch>-en-US.msi.

  The binaries link the C runtime statically (+crt-static), so neither the MSI nor the portable
  zip needs the Visual C++ redistributable. Signing is delegated to sign.ps1 (skipped with a
  warning when no signing secrets are set).

  Needs: Rust (MSVC toolchain + the target), the Windows SDK (rc.exe, signtool.exe),
  and WiX v5 (the setup wizard is ubot-ui.wxi, so no WiX extension):
    dotnet tool install --global wix --version 5.0.2

.EXAMPLE
  pwsh packaging/windows/package.ps1 -Arch x64
  pwsh packaging/windows/package.ps1 -Arch x86 -SkipBuild
  pwsh packaging/windows/package.ps1 -Arch x64 -SkipBuild -Culture en-US
  pwsh packaging/windows/package.ps1 -Arch arm64     # cross-compiled; needs the MSVC ARM64 build tools
#>
param(
  [ValidateSet('x64', 'x86', 'arm64')] [string] $Arch = 'x64',
  [switch] $SkipBuild,
  [switch] $Licensing,
  [ValidateSet('vi-VN', 'en-US')] [string] $Culture = 'vi-VN'
)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path

function Invoke-Native([string] $What, [scriptblock] $Block) {
  Write-Output "==> $What"
  & $Block
  if ($LASTEXITCODE -ne 0) { throw "$What failed with exit code $LASTEXITCODE" }
}

# The version lives in one place: [workspace.package] version in the root Cargo.toml.
$Version = $env:CADCRAFT_VERSION
if (-not $Version) {
  $inPkg = $false
  foreach ($line in Get-Content (Join-Path $Root 'Cargo.toml')) {
    if ($line -match '^\s*\[') { $inPkg = ($line.Trim() -eq '[workspace.package]'); continue }
    if ($inPkg -and $line -match '^\s*version\s*=\s*"([^"]+)"') { $Version = $Matches[1]; break }
  }
}
if (-not $Version) { throw 'could not read [workspace.package] version from Cargo.toml' }
# MSI ProductVersion is numeric (major.minor.build); pre-release tags are dropped there.
$MsiVersion = ($Version -split '-')[0]

$Target = switch ($Arch) { 'x64' { 'x86_64-pc-windows-msvc' } 'x86' { 'i686-pc-windows-msvc' } 'arm64' { 'aarch64-pc-windows-msvc' } }
$Dist = if ($env:DIST) { $env:DIST } else { Join-Path $Root 'dist\release' }
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'target' }
New-Item -ItemType Directory -Force -Path $Dist | Out-Null

if (-not $env:CADCRAFT_BUILD_SHA) { $env:CADCRAFT_BUILD_SHA = (git -C $Root rev-parse HEAD 2>$null) }
if (-not $env:CADCRAFT_BUILD_DATE) { $env:CADCRAFT_BUILD_DATE = (Get-Date).ToUniversalTime().ToString('yyyy-MM-dd') }

Write-Output "UbotCAD $Version for Windows $Arch ($Target)"

if (-not $SkipBuild) {
  # Static CRT: no VC++ redistributable needed. Scoped to the target so host build scripts and
  # proc-macros are unaffected.
  $flagVar = 'CARGO_TARGET_' + ($Target.ToUpper() -replace '-', '_') + '_RUSTFLAGS'
  [Environment]::SetEnvironmentVariable($flagVar, '-C target-feature=+crt-static')
  # Fail the build (rather than warn) if the icon/VERSIONINFO can't be embedded.
  $env:CADCRAFT_REQUIRE_WINRES = '1'
  # Help > Connect to pi-core... offers the company pi-core unless the build environment names another.
  if (-not $env:UBOTCAD_PICORE_URL) { $env:UBOTCAD_PICORE_URL = 'https://pi-core.tekshot.ai' }
  # The licence gate is off by default: opt-in until PI production keys are configured (the
  # licensing build fails to compile without them, on purpose).
  $Features = if ($Licensing) { @('--features', 'cadcraft/picore,cadcraft/licensing') } else { @('--features', 'cadcraft/picore') }
  Invoke-Native "cargo build ($Target)" { cargo build --release --locked -p cadcraft @Features --target $Target }
}

$Bin = Join-Path $TargetDir "$Target\release"

# Check the binary's PE header before packaging. Machine (COFF header) must match -Arch, so an
# x64 build can never ship labelled arm64. Subsystem (optional header): 2 = Windows GUI, 3 = console.
# The app must be GUI so no console window opens with it.
function Get-PeHeader([string] $Path) {
  $bytes = [System.IO.File]::ReadAllBytes($Path)
  $pe = [BitConverter]::ToInt32($bytes, 0x3C)
  return @{ Machine = [BitConverter]::ToUInt16($bytes, $pe + 4); Subsystem = [BitConverter]::ToUInt16($bytes, $pe + 0x5C) }
}
$Machine = switch ($Arch) { 'x64' { 0x8664 } 'x86' { 0x14C } 'arm64' { 0xAA64 } }
foreach ($check in @(,@('cadcraft.exe', 2))) {
  $h = Get-PeHeader (Join-Path $Bin $check[0])
  if ($h.Machine -ne $Machine) { throw "$($check[0]) is for machine 0x$('{0:X}' -f $h.Machine), expected 0x$('{0:X}' -f $Machine) ($Arch)" }
  if ($h.Subsystem -ne $check[1]) { throw "$($check[0]) has PE subsystem $($h.Subsystem), expected $($check[1])" }
  Write-Output "ok $($check[0]): $Arch, PE subsystem $($h.Subsystem)"
}
$Stage = Join-Path $TargetDir "windows-package\$Arch"
Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Stage | Out-Null
# Cargo builds cadcraft.exe; the installed and portable program is UbotCAD.exe.
Copy-Item (Join-Path $Bin 'cadcraft.exe') (Join-Path $Stage 'UbotCAD.exe')

& (Join-Path $PSScriptRoot 'sign.ps1') (Join-Path $Stage 'UbotCAD.exe')

# ---- MSI ---------------------------------------------------------------------------------------
$MsiSuffix = if ($Culture -eq 'vi-VN') { '' } else { "-$Culture" }
$Msi = Join-Path $Dist "UbotCAD-$Version-windows-$Arch$MsiSuffix.msi"
Invoke-Native 'wix build' {
  wix build (Join-Path $PSScriptRoot 'cadcraft.wxs') -arch $Arch `
    -culture $Culture -loc (Join-Path $PSScriptRoot "ubot-ui.$Culture.wxl") `
    -d "Version=$MsiVersion" -d "BinDir=$Stage" -d "IconPath=$(Join-Path $Root 'assets\app-icon\cadcraft.ico')" `
    -o $Msi
}
# wix writes its debug symbols (.wixpdb) next to the MSI; keep them out of the release assets.
Remove-Item -Force -ErrorAction SilentlyContinue ([IO.Path]::ChangeExtension($Msi, '.wixpdb'))
& (Join-Path $PSScriptRoot 'sign.ps1') $Msi

# ---- portable zip ------------------------------------------------------------------------------
$Portable = Join-Path $TargetDir "windows-package\UbotCAD-$Version-windows-$Arch-portable"
Remove-Item -Recurse -Force $Portable -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Portable | Out-Null
Copy-Item (Join-Path $Stage '*.exe') $Portable
foreach ($f in 'README.md', 'LICENSE', 'LICENSE-MIT', 'LICENSE-APACHE') {
  $p = Join-Path $Root $f
  if (Test-Path $p) { Copy-Item $p $Portable }
}
# Builds made with craft-fonts (CRAFT_FONTS_DIR) embed its fonts: ship their licences.
if ($env:CRAFT_FONTS_DIR) {
  foreach ($ofl in Get-ChildItem -Path (Join-Path $env:CRAFT_FONTS_DIR 'fonts\*\OFL.txt') -ErrorAction SilentlyContinue) {
    Copy-Item $ofl.FullName (Join-Path $Portable "OFL-$($ofl.Directory.Name).txt")
  }
}
$Zip = Join-Path $Dist "UbotCAD-$Version-windows-$Arch-portable.zip"
Remove-Item -Force $Zip -ErrorAction SilentlyContinue
Compress-Archive -Path $Portable -DestinationPath $Zip

# Smoke-test the app when this machine can run it. An ARM64 build made on an x64 runner can't run
# here; .github/workflows/windows-arm64.yml installs and runs it on ARM64 instead.
$HostArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
if ($Arch -ne 'arm64' -or $HostArch -eq 'arm64') {
  # The exe is GUI-subsystem: `&` neither waits for it nor shows its output, so run it with a
  # redirected stdout (inherited even by GUI processes) and check exit code and text.
  $VersionOut = Join-Path ([IO.Path]::GetTempPath()) "cadcraft-version-$PID.txt"
  try {
    $p = Start-Process -FilePath (Join-Path $Stage 'UbotCAD.exe') -ArgumentList '--version' `
      -Wait -PassThru -NoNewWindow -RedirectStandardOutput $VersionOut
    $text = if (Test-Path $VersionOut) { (Get-Content -Raw $VersionOut).Trim() } else { '' }
    if ($p.ExitCode -ne 0 -or $text -notmatch '^cadcraft \d+\.\d+\.\d+') {
      throw "cadcraft --version failed (exit $($p.ExitCode)): '$text'"
    }
    Write-Output "ok cadcraft --version: $text"
  } finally { Remove-Item -Force -ErrorAction SilentlyContinue $VersionOut }
} else {
  Write-Output "skipping cadcraft --version: an $Arch build doesn't run on this $HostArch machine"
}
Get-Item $Msi, $Zip | Format-Table Name, Length
