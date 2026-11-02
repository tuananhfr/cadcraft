<# Generate the public update feed only after preparing a licensed desktop release. No upload. #>
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)] [string] $ReleaseDir,
  [Parameter(Mandatory = $true)] [string] $OutputFile
)
$ErrorActionPreference = 'Stop'
$ReleaseDir = (Resolve-Path -LiteralPath $ReleaseDir).Path
$OutputFile = [IO.Path]::GetFullPath($OutputFile)
if (Test-Path -LiteralPath $OutputFile) { throw 'Update manifest output already exists' }
& (Join-Path $PSScriptRoot 'publish-desktop.ps1') -ReleaseDir $ReleaseDir -ValidateOnly
$release = Get-Content -LiteralPath (Join-Path $ReleaseDir 'release.json') -Raw | ConvertFrom-Json
if ($release.version -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$') { throw 'The stable update channel requires a stable numeric version' }
foreach ($part in $release.version.Split('.')) {
  $number = [UInt64]0
  if (-not [UInt64]::TryParse($part, [ref]$number)) { throw 'Update version component is too large' }
}
$assets = @()
foreach ($name in 'UbotCAD-windows-x64.msi', 'UbotCAD-windows-x64-portable.zip') {
  $file = @($release.files | Where-Object { $_.name -ceq $name })[0]
  if ($file.size -gt 536870912) { throw 'Update installer exceeds 512 MiB' }
  $assets += [ordered]@{ name = $name; state = 'uploaded'; digest = "sha256:$($file.sha256)"; size = $file.size }
}
$notes = [IO.File]::ReadAllText((Join-Path $ReleaseDir 'release-notes.md'))
if ($notes.Length -gt 10000) { $notes = $notes.Substring(0,10000) }
$feed = [ordered]@{ product = 'ubotcad'; tag_name = "ubotcad-v$($release.version)"; draft = $false; prerelease = $false; body = $notes; assets = $assets }
$parent = Split-Path -Parent $OutputFile
if (-not (Test-Path -LiteralPath $parent -PathType Container)) { throw 'Update manifest output directory does not exist' }
[IO.File]::WriteAllText($OutputFile, (($feed | ConvertTo-Json -Depth 6) + "`n"), [Text.UTF8Encoding]::new($false))
Write-Output "Prepared update manifest: $OutputFile. Publish it only after the public versioned MSI/ZIP and checksums are available."
