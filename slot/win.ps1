# win.ps1 <what> [args]: what Windows itself knows of Tomada's windows, and a hand's mouse and keys. Prints one line of JSON.
param($what, $a, $b, $c, $d)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
Add-Type @'
using System; using System.Collections.Generic; using System.Runtime.InteropServices; using System.Text;
public class N {
  public struct R { public int L, T, Rr, B; } public struct P { public int X, Y; }
  delegate bool E(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(E e, IntPtr l);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string c, string t);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] public static extern IntPtr Long(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(P p);
  [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint f);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public static List<string> All(uint[] pids) { var o = new List<string>(); EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (Array.IndexOf(pids, p) >= 0) { var s = new StringBuilder(200); GetWindowText(h, s, 200); if (s.Length > 0) o.Add(h.ToInt64() + "|" + s); } return true; }, IntPtr.Zero); return o; }
}
'@
[void][N]::SetProcessDPIAware()
$mine = @(Get-Process tomada-desktop -ea 0 | ? { -not $env:SLOT_APP -or $_.Path -like "$($env:SLOT_APP)*" } | % { [uint32]$_.Id })
function windows {
  @(if ($mine.Count) { [N]::All($mine) | % { $h, $t = $_ -split '\|', 2; $p = [IntPtr][long]$h; $r = New-Object N+R; [void][N]::GetWindowRect($p, [ref]$r); $k = New-Object N+R; [void][N]::GetClientRect($p, [ref]$k); $s = [N]::Long($p, -16).ToInt64(); $x = [N]::Long($p, -20).ToInt64()
    [pscustomobject]@{ h = [long]$h; title = $t; x = $r.L; y = $r.T; w = $r.Rr - $r.L; high = $r.B - $r.T; visible = [N]::IsWindowVisible($p); minimised = [N]::IsIconic($p); frame = ($r.Rr - $r.L - $k.Rr) + ($r.B - $r.T - $k.B); canMinimise = ($s -band 0x20000) -ne 0; topmost = ($x -band 8) -ne 0; tool = ($x -band 0x80) -ne 0; app = ($x -band 0x40000) -ne 0 } } })
}
function to($x, $y) { [void][N]::SetCursorPos([int]$x, [int]$y); $q = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; [N]::mouse_event(0x8001, [int]($x * 65535 / ($q.Width - 1)), [int]($y * 65535 / ($q.Height - 1)), 0, [UIntPtr]::Zero) }
function drag($x, $y, $dx, $dy) { to $x $y; Start-Sleep -Milliseconds 400; [N]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 200; 1..15 | % { to ($x + $dx * $_ / 15) ($y + $dy * $_ / 15); Start-Sleep -Milliseconds 40 }; Start-Sleep -Milliseconds 150; [N]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 500 }
$out = switch ($what) {
  'windows' { $w = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea; @{ area = "$($w.X),$($w.Y) $($w.Width)x$($w.Height)"; right = $w.Right; bottom = $w.Bottom; windows = @(windows) } }
  'drag' { drag ([int]$a) ([int]$b) ([int]($c -replace '^m', '-')) ([int]($d -replace '^m', '-')); @{ windows = @(windows) } }
  'click' { [void][N]::SetCursorPos([int]$a, [int]$b); Start-Sleep -Milliseconds 150; [N]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); [N]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 400; @{ ok = $true } }
  'desktop' { [N]::keybd_event(0x5B, 0, 0, [UIntPtr]::Zero); [N]::keybd_event(0x44, 0, 0, [UIntPtr]::Zero); [N]::keybd_event(0x44, 0, 2, [UIntPtr]::Zero); [N]::keybd_event(0x5B, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 900; @{ windows = @(windows) } }
  'picture' { $s = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object System.Drawing.Bitmap $s.Width, $s.Height; ([System.Drawing.Graphics]::FromImage($i)).CopyFromScreen(0, 0, 0, 0, $i.Size); $i.Save($a); $px = @(); if ($b) { $r = $b -split ','; foreach ($q in @(@(0, 0), @(1, 0), @(0, 1), @(1, 1))) { $x = [int]$r[0] + $q[0] * ([int]$r[2] - 1); $y = [int]$r[1] + $q[1] * ([int]$r[3] - 1); if ($x -ge 0 -and $y -ge 0 -and $x -lt $s.Width -and $y -lt $s.Height) { $k = $i.GetPixel($x, $y); $px += "$($k.R),$($k.G),$($k.B)" } } }; @{ corners = $px } }
  'over' { # another program over the whole screen, then who is seen at a point
    $f = New-Object System.Windows.Forms.Form; $f.FormBorderStyle = 'None'; $f.BackColor = 'DarkRed'; $f.StartPosition = 'Manual'; $f.Bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $f.Show(); $f.Activate(); 1..12 | % { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 80 }
    $p = New-Object N+P; $p.X = [int]$a; $p.Y = [int]$b; $h = [N]::GetAncestor([N]::WindowFromPoint($p), 2); $id = [uint32]0; [void][N]::GetWindowThreadProcessId($h, [ref]$id); $s = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object System.Drawing.Bitmap $s.Width, $s.Height; ([System.Drawing.Graphics]::FromImage($i)).CopyFromScreen(0, 0, 0, 0, $i.Size); $i.Save($c); $f.Close(); @{ seen = (Get-Process -Id $id).Name } }
  'use' { # memory, graphics memory and processor of all of Tomada's programs, over <a> seconds
    $all = Get-CimInstance Win32_Process; $born = @{}; $all | % { $born[[uint32]$_.ProcessId] = $_.CreationDate }
    # A child is younger than its parent: Windows gives the number of a program that has ended to another, whose children these then seem to be.
    $ids = @($mine); do { $n = $ids.Count; $ids = @($ids + @($all | ? { $ids -contains $_.ParentProcessId -and $_.CreationDate -ge $born[[uint32]$_.ParentProcessId] } | % { [uint32]$_.ProcessId }) | sort -Unique) } while ($ids.Count -gt $n)
    $cpu = { ($ids | % { (Get-Process -Id $_ -ea 0).TotalProcessorTime.TotalSeconds } | measure -Sum).Sum }; $t0 = & $cpu; Start-Sleep -Seconds ([int]$a); $t1 = & $cpu; $ps = $ids | % { Get-Process -Id $_ -ea 0 }
    $g = 0; try { $g = ((Get-Counter '\GPU Process Memory(*)\Dedicated Usage' -ea Stop).CounterSamples | ? { $_.InstanceName -match '^pid_(\d+)_' -and $ids -contains [uint32]$Matches[1] } | measure CookedValue -Sum).Sum } catch {}
    @{ programs = @($ps).Count; memoryMB = [int](($ps | measure PrivateMemorySize64 -Sum).Sum / 1MB); graphicsMB = [int]($g / 1MB); cpuPercentOfOneCore = [math]::Round(($t1 - $t0) / [int]$a * 100, 1) } }
  'inside' { $h = [IntPtr][long]$a; $o = @(); $c = [IntPtr]::Zero; while (($c = [N]::FindWindowEx($h, $c, [NullString]::Value, [NullString]::Value)) -ne [IntPtr]::Zero) { $r = New-Object N+R; [void][N]::GetWindowRect($c, [ref]$r); $t = New-Object System.Text.StringBuilder 100; [void][N]::GetClassName($c, $t, 100); $o += "$t $($r.L),$($r.T) $($r.Rr - $r.L)x$($r.B - $r.T) visible $([N]::IsWindowVisible($c))" }; @{ style = ('{0:X}' -f [N]::Long($h, -16).ToInt64()); sizeable = ([N]::Long($h, -16).ToInt64() -band 0x40000) -ne 0; children = $o } }
  'slow' { $h = [IntPtr][long]$a; $o = @(); $x = [int]$b; $y = [int]$c; $see = { $r = New-Object N+R; [void][N]::GetWindowRect($h, [ref]$r); $q = [System.Windows.Forms.Cursor]::Position; "$($r.L),$($r.T) $($r.Rr - $r.L)x$($r.B - $r.T) mouse $($q.X),$($q.Y) down $([System.Windows.Forms.Control]::MouseButtons)" }; to $x $y; Start-Sleep -Milliseconds 400; $o += & $see; [N]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); foreach ($k in 1..10) { Start-Sleep -Milliseconds 250; to ($x - 12 * $k) ($y - 8 * $k); if ($k % 3 -eq 1) { $o += & $see } }; Start-Sleep -Milliseconds 300; $o += & $see; [N]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 700; $o += & $see; @{ seen = $o } }
  'left' { @{ left = @(Get-Process tomada*, ffmpeg -ea 0 | ? { -not $a -or $_.Path -like "$a*" } | % { $_.Name }) } }
}
$out | ConvertTo-Json -Depth 5 -Compress
