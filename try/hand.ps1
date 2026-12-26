. .\try\common.ps1
Add-Type @'
using System; using System.Runtime.InteropServices;
public class M { [DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y); [DllImport("user32.dll")] public static extern void mouse_event(uint f,int x,int y,uint d,IntPtr e); [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }
'@
[M]::SetProcessDPIAware() | Out-Null
Shot 'before'
[M]::SetCursorPos(1650, 870) | Out-Null; Start-Sleep -m 700; Shot 'hover'; [M]::mouse_event(2,0,0,0,0); Start-Sleep -m 300
foreach ($k in 1..30) { [M]::SetCursorPos(1650 - 5 * $k, 870 - 3 * $k) | Out-Null; [M]::mouse_event(1,1,0,0,0); Start-Sleep -m 30 }
[M]::mouse_event(4,0,0,0,0); Start-Sleep 1; [M]::SetCursorPos(700, 5) | Out-Null; Start-Sleep 3; Shot 'moved'
