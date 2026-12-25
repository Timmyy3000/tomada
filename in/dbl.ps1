# dbl.ps1 <file>: opens it the way a person does: a window of Explorer on its folder, and the mouse, twice on the file.
param($file)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Runtime.InteropServices;
public class M { [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e); public static void Click() { mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero); } }
'@
[void][M]::SetProcessDPIAware()
$folder = Split-Path $file; $name = Split-Path $file -Leaf
$runs = { [bool](Get-Process tomada-desktop -ea 0) }
$picture = { param($n) try { $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height; ([System.Drawing.Graphics]::FromImage($i)).CopyFromScreen(0, 0, 0, 0, $i.Size); $i.Save("C:\out\$n.png") } catch { "no picture: $_" } }
$shell = New-Object -ComObject Shell.Application
$shell.Open($folder)
$window = $null
for ($i = 0; $i -lt 40 -and -not $window; $i++) { Start-Sleep -Milliseconds 500; $window = $shell.Windows() | ? { $_.Document.Folder.Self.Path -eq $folder } | Select-Object -First 1 }
if (-not $window) { "no window of Explorer"; exit 1 }
Start-Sleep 2
$h = [IntPtr][long]$window.HWND; [void][M]::SetForegroundWindow($h)
$window.Document.SelectItem($window.Document.Folder.ParseName($name), 1 + 4 + 8 + 16); Start-Sleep 1
$root = [System.Windows.Automation.AutomationElement]::FromHandle($h)
$is = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::ControlTypeProperty), ([System.Windows.Automation.ControlType]::ListItem)
$item = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $is) | ? { $_.Current.Name -like "$([IO.Path]::GetFileNameWithoutExtension($name))*" } | Select-Object -First 1
if (-not $item) { "the file isn't in sight in the window"; & $picture "explorer"; exit 1 }
$r = $item.Current.BoundingRectangle
[void][M]::SetCursorPos([int]($r.X + 40), [int]($r.Y + $r.Height / 2)); Start-Sleep -Milliseconds 300
[M]::Click(); Start-Sleep -Milliseconds 90; [M]::Click()
& $picture "explorer"
for ($i = 0; $i -lt 30 -and -not (& $runs); $i++) { Start-Sleep -Milliseconds 500 }
$app = Get-CimInstance Win32_Process -Filter "Name='tomada-desktop.exe'" | Select-Object -First 1
"$name double-clicked at $([int]($r.X + 40)),$([int]($r.Y + $r.Height / 2)) in Explorer; Tomada runs: $(& $runs)$(if ($app) { ", started by $((Get-Process -Id $app.ParentProcessId -ea 0).Name)" })"
$window.Quit()
