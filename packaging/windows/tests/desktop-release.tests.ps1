# Run with powershell -File packaging/windows/tests/desktop-release.tests.ps1.
# Tests release-bundle integrity using synthetic files, not an actual Windows installer.
$ErrorActionPreference = 'Stop'
$scripts = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$fixture = Join-Path ([IO.Path]::GetTempPath()) ('ubotcad-release-test-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $fixture | Out-Null
$package = Join-Path $fixture 'package'
New-Item -ItemType Directory -Path $package | Out-Null
$portable = Join-Path $fixture 'portable'
New-Item -ItemType Directory -Path $portable | Out-Null
[IO.File]::WriteAllText((Join-Path $portable 'cadcraft.exe'), 'synthetic executable for bundle tests')
[IO.File]::WriteAllText((Join-Path $package 'UbotCAD-1.2.3-windows-x64.msi'), 'synthetic installer for bundle tests')
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($portable, (Join-Path $package 'UbotCAD-1.2.3-windows-x64-portable.zip'))
$release = Join-Path $fixture 'release'
$sha = '1234567890123456789012345678901234567890'
$script:passed = 0
function Assert-Rejected([scriptblock] $Action, [string] $Expected) {
  $rejected = $false
  try { & $Action | Out-Null }
  catch {
    if ($_.Exception.Message -notlike "*$Expected*") { throw "Wrong error: $($_.Exception.Message)" }
    $rejected = $true
  }
  if (-not $rejected) { throw "Expected rejection: $Expected" }
  $script:passed++
}
# The offline commands must never attempt network access or need credentials.
function Invoke-RestMethod { throw 'Unexpected network request' }
function Invoke-WebRequest { throw 'Unexpected network request' }
& (Join-Path $scripts 'prepare-desktop-release.ps1') -PackageDir $package -Version '1.2.3' -SourceCommit $sha -OutputDir $release
& (Join-Path $scripts 'publish-desktop.ps1') -ReleaseDir $release -ValidateOnly
$script:passed++
& (Join-Path $scripts 'publish-desktop.ps1') -ReleaseDir $release -WhatIf
$script:passed++
Assert-Rejected { & (Join-Path $scripts 'prepare-desktop-release.ps1') -PackageDir $package -Version '1.2.3' -SourceCommit $sha -OutputDir $release } 'already exists'
$msi = Join-Path $release 'UbotCAD-windows-x64.msi'
[IO.File]::AppendAllText($msi, 'tamper')
Assert-Rejected { & (Join-Path $scripts 'publish-desktop.ps1') -ReleaseDir $release -ValidateOnly } 'Hash or size mismatch'
Copy-Item -LiteralPath (Join-Path $package 'UbotCAD-1.2.3-windows-x64.msi') -Destination $msi -Force
$checksumFile = Join-Path $release 'SHA256SUMS.txt'
$checksums = [IO.File]::ReadAllText($checksumFile)
[IO.File]::WriteAllText($checksumFile, 'incorrect checksums')
Assert-Rejected { & (Join-Path $scripts 'publish-desktop.ps1') -ReleaseDir $release -ValidateOnly } 'SHA256SUMS.txt'
[IO.File]::WriteAllText($checksumFile, $checksums)
$manifestFile = Join-Path $release 'release.json'
$manifestText = [IO.File]::ReadAllText($manifestFile)
$manifest = $manifestText | ConvertFrom-Json
$manifest.licensing = $false
[IO.File]::WriteAllText($manifestFile, ($manifest | ConvertTo-Json -Depth 5))
Assert-Rejected { & (Join-Path $scripts 'publish-desktop.ps1') -ReleaseDir $release -ValidateOnly } 'licensed Windows x64'
[IO.File]::WriteAllText($manifestFile, $manifestText)
$manifest = $manifestText | ConvertFrom-Json
$manifest.files[0].name = '../outside.msi'
[IO.File]::WriteAllText($manifestFile, ($manifest | ConvertTo-Json -Depth 5))
Assert-Rejected { & (Join-Path $scripts 'publish-desktop.ps1') -ReleaseDir $release -ValidateOnly } 'Missing or duplicate'
[IO.File]::WriteAllText((Join-Path $portable 'cadcraft-cli.exe'), 'must not be distributed')
$badPackage = Join-Path $fixture 'bad-package'
New-Item -ItemType Directory -Path $badPackage | Out-Null
Copy-Item -LiteralPath (Join-Path $package 'UbotCAD-1.2.3-windows-x64.msi') -Destination $badPackage
[IO.Compression.ZipFile]::CreateFromDirectory($portable, (Join-Path $badPackage 'UbotCAD-1.2.3-windows-x64-portable.zip'))
Assert-Rejected { & (Join-Path $scripts 'prepare-desktop-release.ps1') -PackageDir $badPackage -Version '1.2.3' -SourceCommit $sha -OutputDir (Join-Path $fixture 'bad-release') } 'Do not ship cadcraft-cli.exe'
[IO.File]::WriteAllText($manifestFile, $manifestText)
# Exercise GitLab preflight using in-process mocks; no credentials leave this process.
function Invoke-RestMethod {
  param($Uri, $Headers, $Method, $InFile, $ContentType, $Body)
  if ($Method -in @('Put', 'Post')) { throw 'Unexpected upload before preflight passed' }
  if ($Uri -match '/releases/') {
    if ($scenario -eq 'existing-release') { return @{ tag_name = 'ubotcad-v1.2.3' } }
    return $null
  }
  if ($Uri -match '/repository/commits/') { return @{ id = $sha } }
  if ($Uri -match '/repository/tags/') {
    if ($scenario -eq 'tag-conflict') { return @{ commit = @{ id = ('f' * 40) } } }
    return $null
  }
  throw "Unexpected API request: $Uri"
}
function Invoke-WebRequest {
  param($Uri, $Headers, $Method, [switch] $UseBasicParsing)
  if ($scenario -eq 'existing-package' -and $Method -eq 'Head') { return @{ StatusCode = 200 } }
  throw 'Unexpected package request'
}
$savedToken = $env:GITLAB_TOKEN
try {
  $env:GITLAB_TOKEN = 'synthetic-token-not-a-secret'
  $scenario = 'existing-release'
  Assert-Rejected { & (Join-Path $scripts 'publish-desktop.ps1') -ReleaseDir $release -Confirm:$false } 'Release already exists'
  $scenario = 'tag-conflict'
  Assert-Rejected { & (Join-Path $scripts 'publish-desktop.ps1') -ReleaseDir $release -Confirm:$false } 'different commit'
  $scenario = 'existing-package'
  Assert-Rejected { & (Join-Path $scripts 'publish-desktop.ps1') -ReleaseDir $release -Confirm:$false } 'Package file already exists'
} finally { $env:GITLAB_TOKEN = $savedToken }
Write-Output "PASS: $script:passed release-bundle checks; fixtures: $fixture"
