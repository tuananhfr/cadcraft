<# Package the output of package.ps1 for manual publication. No upload or tag creation. #>
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)] [string] $PackageDir,
  [Parameter(Mandatory = $true)] [ValidatePattern('^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$')] [string] $Version,
  [Parameter(Mandatory = $true)] [ValidatePattern('^[0-9a-f]{40}$')] [string] $SourceCommit,
  [Parameter(Mandatory = $true)] [string] $OutputDir
)
$ErrorActionPreference = 'Stop'
$PackageDir = (Resolve-Path -LiteralPath $PackageDir).Path
$OutputDir = [IO.Path]::GetFullPath($OutputDir)
if (Test-Path -LiteralPath $OutputDir) { throw "Output already exists; use a new directory: $OutputDir" }
$inputs = @(
  @{ Source = "UbotCAD-$Version-windows-x64.msi"; Name = 'UbotCAD-windows-x64.msi' },
  @{ Source = "UbotCAD-$Version-windows-x64-portable.zip"; Name = 'UbotCAD-windows-x64-portable.zip' }
)
foreach ($file in $inputs) {
  $path = Join-Path $PackageDir $file.Source
  if (-not (Test-Path -LiteralPath $path -PathType Leaf) -or (Get-Item -LiteralPath $path).Length -eq 0) {
    throw "Missing or empty installer: $path"
  }
}
# A desktop release must not accidentally ship the unrestricted conversion CLI.
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead((Join-Path $PackageDir $inputs[1].Source))
try {
  if (-not @($zip.Entries | Where-Object { $_.Name -eq 'cadcraft.exe' }).Count) { throw 'Portable ZIP has no cadcraft.exe' }
  if (@($zip.Entries | Where-Object { $_.Name -eq 'cadcraft-cli.exe' }).Count) { throw 'Do not ship cadcraft-cli.exe in a desktop release' }
} finally { $zip.Dispose() }
New-Item -ItemType Directory -Path $OutputDir | Out-Null
$files = @()
$checksums = @()
foreach ($file in $inputs) {
  $destination = Join-Path $OutputDir $file.Name
  Copy-Item -LiteralPath (Join-Path $PackageDir $file.Source) -Destination $destination
  $hash = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash.ToLowerInvariant()
  $files += @{ name = $file.Name; sha256 = $hash; size = (Get-Item -LiteralPath $destination).Length }
  $checksums += "$hash  $($file.Name)"
}
$utf8 = New-Object Text.UTF8Encoding($false)
[IO.File]::WriteAllText((Join-Path $OutputDir 'SHA256SUMS.txt'), (($checksums -join "`n") + "`n"), $utf8)
$manifest = [ordered]@{
  version = $Version
  source_commit = $SourceCommit
  built_at = [DateTime]::UtcNow.ToString('o')
  platform = 'windows-x64'
  licensing = $true
  files = $files
}
[IO.File]::WriteAllText((Join-Path $OutputDir 'release.json'), ($manifest | ConvertTo-Json -Depth 5), $utf8)
$notes = @"
# UbotCAD $Version

Windows 10/11, 64-bit. Install UbotCAD-windows-x64.msi, or extract the portable ZIP and run cadcraft.exe.
Sign in with your UbotBuild account (Help > Account) to edit drawings; viewing and saving need no sign-in.

Source commit: $SourceCommit
Verify downloads against SHA256SUMS.txt.
If the installers are unsigned, Windows may display a SmartScreen warning.
"@
[IO.File]::WriteAllText((Join-Path $OutputDir 'release-notes.md'), $notes, $utf8)
Write-Output "Release bundle ready: $OutputDir"
