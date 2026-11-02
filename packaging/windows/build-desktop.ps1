<#
.SYNOPSIS
  Build licensed Windows x64 MSI/ZIP locally and prepare a manual release bundle.
.EXAMPLE
  powershell -File packaging/windows/build-desktop.ps1 -FontsDir ../craft-fonts
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)] [string] $FontsDir,
  [string] $OutputDir
)
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
foreach ($tool in 'git', 'cargo', 'rustup', 'wix') { Get-Command $tool -ErrorAction Stop | Out-Null }
function Read-Git([string[]] $GitArgs) {
  $value = & git @GitArgs
  if ($LASTEXITCODE -ne 0) { throw "git failed: $($GitArgs -join ' ')" }
  return $value
}
$sourceCommit = Read-Git -GitArgs @('-C', $repoRoot, 'rev-parse', 'HEAD')
$dirty = @(Read-Git -GitArgs @('-C', $repoRoot, 'status', '--porcelain', '--untracked-files=no'))
if ($dirty.Count) { throw 'Commit tracked changes before building a release, so its source commit is reproducible.' }
$version = $null
$inPackage = $false
foreach ($line in Get-Content -LiteralPath (Join-Path $repoRoot 'Cargo.toml')) {
  if ($line -match '^\s*\[') { $inPackage = $line.Trim() -eq '[workspace.package]'; continue }
  if ($inPackage -and $line -match '^\s*version\s*=\s*"([^"]+)"') { $version = $Matches[1]; break }
}
if (-not $version) { throw 'Missing workspace package version' }
$FontsDir = (Resolve-Path -LiteralPath $FontsDir).Path
$fontCommit = Read-Git -GitArgs @('-C', $FontsDir, 'rev-parse', 'HEAD')
if ($fontCommit -ne 'b7dfde98c6d9d5db761c405732f9ef6d58bec192') { throw 'Check out craft-fonts commit b7dfde98c6d9d5db761c405732f9ef6d58bec192 before building.' }
if (@(Read-Git -GitArgs @('-C', $FontsDir, 'status', '--porcelain', '--untracked-files=no')).Count) { throw 'Font checkout has tracked changes' }
if (-not $OutputDir) { $OutputDir = Join-Path $repoRoot "dist/desktop/$version-$($sourceCommit.Substring(0,12))" }
$OutputDir = [IO.Path]::GetFullPath($OutputDir)
if (Test-Path -LiteralPath $OutputDir) { throw "Release directory already exists: $OutputDir" }
$packageDir = Join-Path ([IO.Path]::GetTempPath()) ('ubotcad-package-' + [guid]::NewGuid().ToString('N'))
# Save caller environment; package.ps1 builds using --locked and static MSVC CRT.
$envNames = @('CRAFT_FONTS_DIR','DIST','CADCRAFT_VERSION','CADCRAFT_BUILD_SHA','CADCRAFT_BUILD_DATE','CADCRAFT_REQUIRE_WINRES','CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS')
$saved = @{}
foreach ($name in $envNames) { $saved[$name] = [Environment]::GetEnvironmentVariable($name) }
Push-Location $repoRoot
try {
  $env:CRAFT_FONTS_DIR = $FontsDir
  $env:DIST = $packageDir
  $env:CADCRAFT_VERSION = $version
  $env:CADCRAFT_BUILD_SHA = $sourceCommit
  $env:CADCRAFT_BUILD_DATE = [DateTime]::UtcNow.ToString('yyyy-MM-dd')
  & (Join-Path $PSScriptRoot 'package.ps1') -Arch x64 -Licensing
  & (Join-Path $PSScriptRoot 'prepare-desktop-release.ps1') -PackageDir $packageDir -Version $version -SourceCommit $sourceCommit -OutputDir $OutputDir
} finally {
  Pop-Location
  foreach ($name in $envNames) { [Environment]::SetEnvironmentVariable($name, $saved[$name]) }
}
