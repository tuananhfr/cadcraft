# LS-04 DIALOG commands in AutoCAD 2025 with its GUI (acad.exe), the DCL dialogs answered OK.
# Only window messages: the process is started minimized without activation, each dialog of
# that process is read (controls, PrintWindow picture) and its default button is sent as
# WM_COMMAND with PostMessage. No screen capture, no foreground change, no real input.
param([string]$Only = "", [string]$Src = "C:\project\erpcons-workspace\ls04b", [string]$Dir = "C:\project\erpcons-workspace\ls04gui", [int]$Timeout = 240)

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;

public static class Gui {
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, EnumProc f, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, StringBuilder l, uint f, uint t, out IntPtr r);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
    [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct STARTUPINFO { public int cb; public string r, d, t; public int x, y, w, h, cx, cy, fill, flags; public short show, r2; public IntPtr r3, i, o, e; }
    [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr hp, ht; public int pid, tid; }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inh, uint flags, IntPtr env, string cwd, ref STARTUPINFO si, out PI pi);

    // Started minimized and not activated (SW_SHOWMINNOACTIVE).
    public static int Start(string exe, string args) {
        var si = new STARTUPINFO(); si.cb = Marshal.SizeOf(si); si.flags = 1; si.show = 7;
        PI pi;
        if (!CreateProcess(exe, "\"" + exe + "\" " + args, IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, null, ref si, out pi)) return 0;
        return pi.pid;
    }

    static string Cls(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
    static string Text(IntPtr h) {
        IntPtr r; var s = new StringBuilder(4096);
        SendMessageTimeout(h, 0x000D, (IntPtr)4096, s, 2, 1000, out r); // WM_GETTEXT
        return s.ToString();
    }

    // Visible top-level dialog windows of process pid: Win32 (#32770) and DCL (adesk_dlg...).
    public static List<IntPtr> Dialogs(int pid) {
        var found = new List<IntPtr>();
        EnumWindows((h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == (uint)pid && IsWindowVisible(h)) { string c = Cls(h); if (c == "#32770" || c.StartsWith("adesk_dlg")) found.Add(h); }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static string Title(IntPtr h) { return Text(h); }

    // Every top-level window of process pid: handle|class|visible|title.
    public static string All(int pid) {
        var sb = new StringBuilder();
        EnumWindows((h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == (uint)pid) sb.Append((long)h).Append('|').Append(Cls(h)).Append('|').Append(IsWindowVisible(h) ? 1 : 0).Append('|').Append(Text(h)).Append((char)10);
            return true;
        }, IntPtr.Zero);
        return sb.ToString();
    }

    // Each control: class|id|style hex|visible|text (list boxes and combo boxes with their items).
    public static string Describe(IntPtr dlg) {
        var sb = new StringBuilder();
        EnumChildWindows(dlg, (h, l) => {
            string c = Cls(h);
            sb.Append(c).Append('|').Append(GetDlgCtrlID(h)).Append('|').Append(GetWindowLong(h, -16).ToString("X8"))
              .Append('|').Append(IsWindowVisible(h) ? 1 : 0).Append('|').Append(Text(h).Replace("\r", "").Replace("\n", "\\n"));
            IntPtr r;
            if (c == "ComboBox") {
                SendMessageTimeout(h, 0x0146, IntPtr.Zero, IntPtr.Zero, 2, 1000, out r); // CB_GETCOUNT
                int n = (int)r; IntPtr sel; SendMessageTimeout(h, 0x0147, IntPtr.Zero, IntPtr.Zero, 2, 1000, out sel);
                sb.Append("|sel=").Append((int)sel).Append("|n=").Append(n);
                for (int i = 0; i < n && i < 50; i++) { var s = new StringBuilder(1024); SendMessageTimeout(h, 0x0148, (IntPtr)i, s, 2, 1000, out r); sb.Append("|").Append(s); }
            } else if (c == "ListBox") {
                SendMessageTimeout(h, 0x018B, IntPtr.Zero, IntPtr.Zero, 2, 1000, out r); // LB_GETCOUNT
                int n = (int)r; IntPtr sel; SendMessageTimeout(h, 0x0188, IntPtr.Zero, IntPtr.Zero, 2, 1000, out sel);
                sb.Append("|sel=").Append((int)sel).Append("|n=").Append(n);
                for (int i = 0; i < n && i < 50; i++) { var s = new StringBuilder(1024); SendMessageTimeout(h, 0x0189, (IntPtr)i, s, 2, 1000, out r); sb.Append("|").Append(s); }
            } else if (c == "Button") {
                SendMessageTimeout(h, 0x00F0, IntPtr.Zero, IntPtr.Zero, 2, 1000, out r); // BM_GETCHECK
                sb.Append("|check=").Append((int)r);
            }
            sb.Append('\n');
            return true;
        }, IntPtr.Zero);
        return sb.ToString();
    }

    // The dialog's own picture (PW_RENDERFULLCONTENT), not the screen.
    public static bool Picture(IntPtr h, string path) {
        RECT r; if (!GetWindowRect(h, out r)) return false;
        int w = r.R - r.L, hh = r.B - r.T; if (w <= 0 || hh <= 0) return false;
        using (var bmp = new Bitmap(w, hh)) {
            using (var g = Graphics.FromImage(bmp)) { IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); }
            bmp.Save(path, ImageFormat.Png);
        }
        return true;
    }

    // The default button (DM_GETDEFID), else a button reading OK; -1 when neither.
    public static int DefaultId(IntPtr dlg) {
        IntPtr r;
        SendMessageTimeout(dlg, 0x0400, IntPtr.Zero, IntPtr.Zero, 2, 1000, out r); // DM_GETDEFID
        long v = (long)r;
        if ((v >> 16) == 0x534B) return (int)(v & 0xFFFF);
        int id = -1;
        EnumChildWindows(dlg, (h, l) => {
            if (Cls(h) == "Button") { string t = Text(h).Replace("&", "").Trim().ToUpperInvariant(); if (t == "OK") { id = GetDlgCtrlID(h); return false; } }
            return true;
        }, IntPtr.Zero);
        return id;
    }

    public static IntPtr Child(IntPtr dlg, int id) {
        IntPtr f = IntPtr.Zero;
        EnumChildWindows(dlg, (h, l) => { if (GetDlgCtrlID(h) == id) { f = h; return false; } return true; }, IntPtr.Zero);
        return f;
    }

    // BN_CLICKED of control id, posted to the dialog.
    public static bool Press(IntPtr dlg, int id) {
        return PostMessage(dlg, 0x0111, (IntPtr)(id & 0xFFFF), Child(dlg, id)); // WM_COMMAND
    }
}
"@

$acad = "C:\Program Files\Autodesk\AutoCAD 2025\acad.exe"
New-Item -ItemType Directory -Force $Dir | Out-Null
$Names = if ($Only) { $Only -split "," } else { (Import-Csv "C:\project\erpcons-workspace\cc-mv2\docs\master-v2\oracle\ls04\results.csv" | Where-Object { $_.result -eq "DIALOG" }).command }
foreach ($Name in $Names) {
  $logs = Join-Path $Dir "$Name.logs"
  if (Test-Path $logs) { Remove-Item -Recurse -Force $logs }
  New-Item -ItemType Directory -Force $logs | Out-Null
  $lp = ($logs -replace '\\', '/') + "/"
  $scr = Get-Content (Join-Path $Src "$Name.scr")
  $out = New-Object System.Collections.Generic.List[string]
  foreach ($l in $scr) {
    $out.Add($l)
    if ($l -eq '(setvar "FILEDIA" 0)') { $out.Add("(setvar `"LOGFILEPATH`" `"$lp`")"); $out.Add('(setvar "LOGFILEMODE" 1)') }
  }
  $gscr = Join-Path $Dir "$Name.scr"
  [IO.File]::WriteAllLines($gscr, $out)
  $events = New-Object System.Collections.Generic.List[string]
  $pid_ = [Gui]::Start($acad, "/nologo /b `"$gscr`"")
  if ($pid_ -eq 0) { "$Name could not start"; continue }
  $p = Get-Process -Id $pid_
  $seen = @{}
  $listed = 0
  $n = 0
  $sw = [Diagnostics.Stopwatch]::StartNew()
  while (-not $p.HasExited -and $sw.Elapsed.TotalSeconds -lt $Timeout) {
    Start-Sleep -Milliseconds 700
    $log = Get-ChildItem $logs -Filter *.log -ErrorAction SilentlyContinue | Select-Object -First 1
    $started = $log -and ((Get-Content $log.FullName -Raw -ErrorAction SilentlyContinue) -match "#CMD")
    if ($started -and $seen.Count -eq 0 -and $listed -lt 2 -and $sw.Elapsed.TotalSeconds -gt (60 + 30 * $listed)) { $listed++; $events.Add("WINDOWS at $([int]$sw.Elapsed.TotalSeconds)s`n$([Gui]::All($pid_))") }
    foreach ($d in [Gui]::Dialogs($pid_)) {
      $k = [string]$d
      if (-not $seen.ContainsKey($k)) { $seen[$k] = @{ at = $sw.Elapsed.TotalSeconds; pressed = 0 } }
      $s = $seen[$k]
      if ($sw.Elapsed.TotalSeconds - $s.at -lt 2) { continue }  # let it fill its tiles
      if (-not $started) {
        if ($s.pressed -eq 0) { $n++; $events.Add("BEFORE-CMD dialog `"$([Gui]::Title($d))`"`n$([Gui]::Describe($d))"); [Gui]::Picture($d, (Join-Path $Dir "$Name.pre$n.png")) | Out-Null; $s.pressed = -1 }
        continue
      }
      if ($s.pressed -ge 3) { continue }
      if ($s.pressed -eq 0) {
        $n++
        $events.Add("DIALOG $n `"$([Gui]::Title($d))`" at $([int]$sw.Elapsed.TotalSeconds)s`n$([Gui]::Describe($d))")
        [Gui]::Picture($d, (Join-Path $Dir "$Name.d$n.png")) | Out-Null
      }
      if ($s.pressed -ge 0 -and ($sw.Elapsed.TotalSeconds - $s.at) -ge (2 + 4 * $s.pressed)) {
        $id = [Gui]::DefaultId($d)
        $events.Add("PRESS $id on `"$([Gui]::Title($d))`" (try $($s.pressed + 1))")
        if ($id -ge 0) { [Gui]::Press($d, $id) | Out-Null }
        $s.pressed++
      }
    }
  }
  if (-not $p.HasExited) { $events.Add("#KILLED after $Timeout s"); $p.Kill(); Start-Sleep 2 }
  [IO.File]::WriteAllLines((Join-Path $Dir "$Name.events.txt"), $events)
  $log = Get-ChildItem $logs -Filter *.log -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1
  $t = if ($log) { (Get-Content $log.FullName -Raw) -replace "`0", "" } else { "" }
  $i = $t.IndexOf("#CMD")
  $t = $t.Substring([Math]::Max($i, 0)) -replace "(\r?\n){2,}", "`n"
  if ($events -match "#KILLED") { $t += "`n#KILLED" }
  [IO.File]::WriteAllText((Join-Path $Dir "$Name.acad.txt"), $t, (New-Object Text.UTF8Encoding($true)))
  "$Name done: $n dialog(s), $([int]$sw.Elapsed.TotalSeconds) s"
}
