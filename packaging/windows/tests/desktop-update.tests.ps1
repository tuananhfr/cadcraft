$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$scripts = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$fixture = Join-Path ([IO.Path]::GetTempPath()) ('ubotcad-update-test-' + [guid]::NewGuid().ToString('N'))
$package = Join-Path $fixture 'package'
$portable = Join-Path $fixture 'portable'
New-Item -ItemType Directory -Path $package,$portable -Force | Out-Null
[IO.File]::WriteAllText((Join-Path $package 'UbotCAD-1.2.3-windows-x64.msi'), 'synthetic installer')
[IO.File]::WriteAllText((Join-Path $portable 'cadcraft.exe'), 'synthetic application')
[IO.Compression.ZipFile]::CreateFromDirectory($portable, (Join-Path $package 'UbotCAD-1.2.3-windows-x64-portable.zip'))
$release = Join-Path $fixture 'release'
& (Join-Path $scripts 'prepare-desktop-release.ps1') -PackageDir $package -Version '1.2.3' -SourceCommit ('a'*40) -OutputDir $release
$output = Join-Path $fixture 'latest.json'
$rejected = $false
try { & (Join-Path $scripts 'prepare-desktop-update.ps1') -ReleaseDir $release -OutputFile $output }
catch { $rejected = $_.Exception.Message -like '*SigningKeyFile is required*' }
if (-not $rejected -or (Test-Path $output)) { throw 'Unsigned output was accepted without explicit LegacyOnly' }
& (Join-Path $scripts 'prepare-desktop-update.ps1') -LegacyOnly -ReleaseDir $release -OutputFile $output
$feed = Get-Content -LiteralPath $output -Raw | ConvertFrom-Json
if ($feed.product -ne 'ubotcad' -or $feed.tag_name -ne 'ubotcad-v1.2.3' -or $feed.draft -ne $false -or $feed.prerelease -ne $false) { throw 'Wrong update identity' }
if ($feed.assets.Count -ne 2 -or $feed.assets[0].digest -notmatch '^sha256:[0-9a-f]{64}$') { throw 'Missing complete package metadata' }
$rejected = $false
try { & (Join-Path $scripts 'prepare-desktop-update.ps1') -LegacyOnly -ReleaseDir $release -OutputFile $output }
catch { $rejected = $_.Exception.Message -like '*already exists*' }
if (-not $rejected) { throw 'Existing feed was not protected' }
$manifestFile = Join-Path $release 'release.json'
$originalManifest = [IO.File]::ReadAllText($manifestFile)
foreach ($badVersion in '1.2.4-rc.1','18446744073709551616.0.0') {
  $manifest = $originalManifest | ConvertFrom-Json
  $manifest.version = $badVersion
  [IO.File]::WriteAllText($manifestFile, ($manifest | ConvertTo-Json -Depth 6))
  $rejected = $false
  try { & (Join-Path $scripts 'prepare-desktop-update.ps1') -LegacyOnly -ReleaseDir $release -OutputFile (Join-Path $fixture 'invalid-version.json') }
  catch { $rejected = $true }
  if (-not $rejected -or (Test-Path (Join-Path $fixture 'invalid-version.json'))) { throw 'Invalid stable version was advertised' }
}
[IO.File]::WriteAllText($manifestFile,$originalManifest)
[IO.File]::AppendAllText((Join-Path $release 'UbotCAD-windows-x64.msi'), 'tamper')
$rejected = $false
try { & (Join-Path $scripts 'prepare-desktop-update.ps1') -LegacyOnly -ReleaseDir $release -OutputFile (Join-Path $fixture 'bad.json') }
catch { $rejected = $_.Exception.Message -like '*Hash or size mismatch*' }
if (-not $rejected -or (Test-Path (Join-Path $fixture 'bad.json'))) { throw 'Tampered installer was advertised' }
'PASS: update feed identity, package hashes, existing-output protection, version bounds and tampering checks'
