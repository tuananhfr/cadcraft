param([string]$Name)
$dir = "C:\project\erpcons-workspace\cmd-oracle"
$p = Start-Process -FilePath "C:\Program Files\Autodesk\AutoCAD 2025\accoreconsole.exe" -ArgumentList "/s `"$dir\$Name.scr`" /l en-US" -RedirectStandardOutput "$dir\$Name.raw" -NoNewWindow -PassThru
if (-not $p.WaitForExit(90000)) { $p.Kill(); "killed" }
$t = (Get-Content "$dir\$Name.raw" -Raw) -replace "`0", ""
$i = $t.IndexOf("menu utilities loaded.")
$t = $t.Substring([Math]::Max($i, 0)) -replace "(\r?\n){2,}", "`n"
Set-Content -Path "$dir\$Name.out" -Value $t -Encoding utf8
$t
