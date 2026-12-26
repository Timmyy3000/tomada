# Drags C:\Films\Pier.mp4 out of an Explorer window onto Tomada, as a hand does, with a picture while it hovers.
. .\try\common.ps1
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Runtime.InteropServices;
public class M { [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y); [DllImport("user32.dll")] public static extern void mouse_event(uint f,int x,int y,uint d,IntPtr e);
[DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int t,bool r); [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h,int n); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }
'@
[M]::SetProcessDPIAware() | Out-Null
$t = (Get-Process tomada-desktop | ? MainWindowHandle -ne 0)[0].MainWindowHandle
[M]::ShowWindow($t, 9) | Out-Null; [M]::MoveWindow($t, 640, 60, 1200, 800, $true) | Out-Null
Start-Process explorer.exe C:\Films; Start-Sleep 5
$root = [System.Windows.Automation.AutomationElement]::RootElement
$w = $null; foreach ($x in $root.FindAll('Children', [System.Windows.Automation.Condition]::TrueCondition)) { if ($x.Current.ClassName -eq 'CabinetWClass') { $w = $x } }
[M]::MoveWindow([IntPtr]$w.Current.NativeWindowHandle, 40, 300, 720, 460, $true) | Out-Null; [M]::SetForegroundWindow([IntPtr]$w.Current.NativeWindowHandle) | Out-Null; Start-Sleep 2
$i = $w.FindFirst('Descendants', (New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::NameProperty), 'Pier.mp4'))
if (!$i) { $i = $w.FindFirst('Descendants', (New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::NameProperty), 'Pier')) }
$r = $i.Current.BoundingRectangle; "file at $r"
$x = [int]($r.X + [Math]::Min(40, $r.Width / 2)); $y = [int]($r.Y + $r.Height / 2)
[M]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -m 300; [M]::mouse_event(2,0,0,0,0); Start-Sleep -m 300
foreach ($k in 1..30) { [M]::SetCursorPos([int]($x + (1250 - $x) * $k / 30), [int]($y + (460 - $y) * $k / 30)) | Out-Null; [M]::mouse_event(1,1,0,0,0); Start-Sleep -m 40 }
Start-Sleep 1; Shot 'drag-over'; [M]::mouse_event(4,0,0,0,0); Start-Sleep 1; [M]::SetCursorPos(5, 5) | Out-Null
Stop-Process -Name explorer -Force -ea 0; "dropped"
