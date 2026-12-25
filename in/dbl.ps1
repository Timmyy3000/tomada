# dbl.ps1 <file>: opens it the way a person does, in a window of Explorer on its folder: selected, then Enter; when the
# machine gives that window no keys, by the window's own "open" for what is selected in it. Says which.
param($file)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$folder = Split-Path $file; $name = Split-Path $file -Leaf
$runs = { [bool](Get-Process tomada-desktop -ea 0) }
$shell = New-Object -ComObject Shell.Application
$shell.Open($folder)
$window = $null
for ($i = 0; $i -lt 40 -and -not $window; $i++) { Start-Sleep -Milliseconds 500; $window = $shell.Windows() | ? { $_.Document.Folder.Self.Path -eq $folder } | Select-Object -First 1 }
if (-not $window) { "no window of Explorer"; exit 1 }
Start-Sleep 1
$window.Document.SelectItem($window.Document.Folder.ParseName($name), 1 + 4 + 8 + 16)
$front = (New-Object -ComObject WScript.Shell).AppActivate($window.LocationName)
Start-Sleep 1
[System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
for ($i = 0; $i -lt 12 -and -not (& $runs); $i++) { Start-Sleep -Milliseconds 500 }
$by = "Enter"
if (-not (& $runs)) {
  $by = "the window's own open (Enter did nothing, window in front: $front)"
  $picked = $window.Document.SelectedItems()
  $picked.Item(0).InvokeVerb()
  for ($i = 0; $i -lt 20 -and -not (& $runs); $i++) { Start-Sleep -Milliseconds 500 }
}
$app = Get-CimInstance Win32_Process -Filter "Name='tomada-desktop.exe'" | Select-Object -First 1
"$name opened by $by; Tomada runs: $(& $runs), started by $((Get-Process -Id $app.ParentProcessId -ea 0).Name)"
try { $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height; ([System.Drawing.Graphics]::FromImage($i)).CopyFromScreen(0, 0, 0, 0, $i.Size); $i.Save("C:\out\explorer.png") } catch { "no picture: $_" }
$window.Quit()
