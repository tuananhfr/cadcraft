<#
.SYNOPSIS
  Optionally upload a locally built release to GitLab. Does not build or use SSH to a web server.
.DESCRIPTION
  Read GITLAB_TOKEN from the process environment (API scope, company project access).
  -ValidateOnly checks the bundle without authentication or network access.
  -WhatIf shows the planned publication without authentication or network access.
#>
[CmdletBinding(SupportsShouldProcess = $true)]
param(
  [Parameter(Mandatory = $true)] [string] $ReleaseDir,
  [switch] $ValidateOnly
)
$ErrorActionPreference = 'Stop'
$ReleaseDir = (Resolve-Path -LiteralPath $ReleaseDir).Path
$manifest = Get-Content -LiteralPath (Join-Path $ReleaseDir 'release.json') -Raw | ConvertFrom-Json
if ($manifest.version -notmatch '^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$') { throw 'Invalid release version' }
if ($manifest.source_commit -notmatch '^[0-9a-f]{40}$') { throw 'Invalid source commit' }
if ($manifest.licensing -ne $true -or $manifest.platform -ne 'windows-x64') { throw 'Expected licensed Windows x64 release' }
$names = @('UbotCAD-windows-x64.msi', 'UbotCAD-windows-x64-portable.zip')
if (@($manifest.files).Count -ne 2) { throw 'Expected exactly MSI and ZIP in release.json' }
$checksumLines = @()
foreach ($name in $names) {
  $entries = @($manifest.files | Where-Object { $_.name -ceq $name })
  if ($entries.Count -ne 1) { throw "Missing or duplicate manifest entry: $name" }
  $file = Get-Item -LiteralPath (Join-Path $ReleaseDir $name)
  $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($file.Length -le 0 -or $file.Length -ne $entries[0].size -or $hash -cne $entries[0].sha256) { throw "Hash or size mismatch: $name" }
  $checksumLines += "$hash  $name"
}
$checksums = [IO.File]::ReadAllText((Join-Path $ReleaseDir 'SHA256SUMS.txt')).Replace("`r`n", "`n")
if ($checksums -cne (($checksumLines -join "`n") + "`n")) { throw 'SHA256SUMS.txt does not match release.json' }
$notes = Get-Content -LiteralPath (Join-Path $ReleaseDir 'release-notes.md') -Raw
$tag = "ubotcad-v$($manifest.version)"
Write-Output "Validated $tag at $($manifest.source_commit)"
if ($ValidateOnly) { return }
if (-not $PSCmdlet.ShouldProcess('lpcteam/ubotcad', "Upload desktop files and publish $tag")) { return }
if (-not $env:GITLAB_TOKEN) { throw 'Set GITLAB_TOKEN in your local environment (API scope); do not put it in a file or commit.' }
$api = 'https://gitlab.com/api/v4/projects/lpcteam%2Fubotcad'
$headers = @{ 'PRIVATE-TOKEN' = $env:GITLAB_TOKEN }
function Get-Optional([string] $Uri) {
  try { return Invoke-RestMethod -Uri $Uri -Headers $headers -Method Get }
  catch {
    if ($_.Exception.Response -and [int]$_.Exception.Response.StatusCode -eq 404) { return $null }
    throw
  }
}
# Complete preflight before uploading. Never move existing tags or replace published releases.
if (Get-Optional "$api/releases/$tag") { throw "Release already exists: $tag. Bump the version for a new release." }
$commit = Invoke-RestMethod -Uri "$api/repository/commits/$($manifest.source_commit)" -Headers $headers
if ($commit.id -ne $manifest.source_commit) { throw 'Source commit must be pushed to the company GitLab first' }
$existingTag = Get-Optional "$api/repository/tags/$tag"
if ($existingTag -and $existingTag.commit.id -ne $manifest.source_commit) { throw "Tag $tag already points to a different commit; bump the version." }
$packagePath = "$api/packages/generic/ubotcad-desktop/$($manifest.version)"
$uploadNames = $names + @('SHA256SUMS.txt', 'release.json', 'release-notes.md')
# Refuse existing package files, including a partial upload, rather than overwrite artifacts.
foreach ($name in $uploadNames) {
  $uri = "$packagePath/$name"
  $response = $null
  try { $response = Invoke-WebRequest -UseBasicParsing -Uri $uri -Method Head -Headers $headers }
  catch { if (-not $_.Exception.Response -or [int]$_.Exception.Response.StatusCode -ne 404) { throw } }
  if ($response) { throw "Package file already exists: $name. Inspect the partial upload before retrying; this script never overwrites files." }
}
$links = @()
foreach ($name in $uploadNames) {
  $uri = "$packagePath/$name"
  Invoke-RestMethod -Uri $uri -Method Put -Headers $headers -InFile (Join-Path $ReleaseDir $name) -ContentType 'application/octet-stream' | Out-Null
  $links += @{ name = $name; url = $uri; direct_asset_path = "/$name"; link_type = 'package' }
}
$body = @{
  name = "UbotCAD $($manifest.version)"
  tag_name = $tag
  ref = $manifest.source_commit
  description = $notes
  assets = @{ links = $links }
} | ConvertTo-Json -Depth 6
Invoke-RestMethod -Uri "$api/releases" -Method Post -Headers $headers -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes($body)) | Out-Null
Write-Output "Published https://gitlab.com/lpcteam/ubotcad/-/releases/$tag"
