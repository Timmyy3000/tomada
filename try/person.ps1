# What a person does in PowerShell with the line that Tomada copied, and what they see: person.ps1 <claude|codex> <install|sign>
param($who, $what) . .\try\common.ps1
Add-Type @'
using System; using System.Runtime.InteropServices;
public class W { [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h,int n); [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int t,bool r); }
'@
# A new window with the PATH of now, and a name that is nobody's.
$home_ = $env:USERPROFILE
Start-Process conhost.exe -ArgumentList 'powershell.exe -NoLogo -NoProfile -NoExit -Command "function prompt { ''PS C:\Users\You> '' }; $env:Path = [Environment]::GetEnvironmentVariable(''Path'',''Machine'') + '';'' + [Environment]::GetEnvironmentVariable(''Path'',''User''); $env:PSModulePath = $null; cd $env:USERPROFILE; Clear-Host"'
Start-Sleep 4
$q = Get-Process powershell, conhost -ea 0 | ? MainWindowHandle -ne 0 | Sort-Object StartTime | Select-Object -Last 1; $h = $q.MainWindowHandle
[W]::MoveWindow($h, 40, 40, 1000, 560, $true) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1; "window of $($q.Name)"; "copied: $(Get-Clipboard)"
Shot "$who-$what-0-open"
[System.Windows.Forms.SendKeys]::SendWait('^v'); Start-Sleep 2; Shot "$who-$what-1-pasted"; [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
if ($what -eq 'install') {
  $f = if ($who -eq 'claude') { "$home_\.local\bin\claude.exe" } else { "$env:LOCALAPPDATA\Programs\OpenAI\Codex\bin\codex.exe" }
  foreach ($i in 1..60) { Start-Sleep 3; if (Test-Path $f) { "there after $(3 * $i) s"; break } }
  foreach ($i in 1, 2, 3) { Start-Sleep 6; [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep -m 600; Shot "$who-$what-2-after$i" }
} else {
  Start-Sleep 9; Shot "$who-$what-2-browser"
  # The browser lies over it.
  [W]::ShowWindow($h, 6) | Out-Null; Start-Sleep 1; [W]::ShowWindow($h, 9) | Out-Null; [W]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1; Shot "$who-$what-3-terminal"
  Get-Process | ? MainWindowTitle | % { "$($_.Name): $($_.MainWindowTitle)" }
  Get-Process msedge, chrome, firefox -ea 0 | Stop-Process -Force
}
