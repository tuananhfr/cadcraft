param([string]$Only = "", [string]$Dir = "C:\project\erpcons-workspace\ls04")
$Names = if ($Only) { $Only -split "," } else { Get-ChildItem "$Dir\*.scr" | ForEach-Object { $_.BaseName } }
foreach ($Name in $Names) {
  $p = Start-Process -FilePath "C:\Program Files\Autodesk\AutoCAD 2025\accoreconsole.exe" -ArgumentList "/s `"$Dir\$Name.scr`" /l en-US" -RedirectStandardOutput "$Dir\$Name.raw" -NoNewWindow -PassThru
  if (-not $p.WaitForExit(45000)) { $p.Kill(); Add-Content "$Dir\$Name.raw" "#KILLED" }
  $t = (Get-Content "$Dir\$Name.raw" -Raw) -replace "`0", ""
  $i = $t.IndexOf("#CMD")
  $t = $t.Substring([Math]::Max($i, 0)) -replace "(\r?\n){2,}", "`n"
  Set-Content -Path "$Dir\$Name.acad.txt" -Value $t -Encoding utf8
  "$Name done"
}
