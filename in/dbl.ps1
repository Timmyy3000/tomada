# dbl.ps1 <file>: opens it the way a person does: a window of Explorer on its folder, the file selected, Enter.
param($file)
Add-Type -AssemblyName System.Windows.Forms
$folder = Split-Path $file; $name = Split-Path $file -Leaf
$shell = New-Object -ComObject Shell.Application
$shell.Open($folder)
$window = $null
for ($i = 0; $i -lt 40 -and -not $window; $i++) { Start-Sleep -Milliseconds 500; $window = $shell.Windows() | ? { $_.Document.Folder.Self.Path -eq $folder } | Select-Object -First 1 }
if (-not $window) { "no window of Explorer"; exit 1 }
Start-Sleep 1
# Selected alone, in sight and with the keys on it.
$window.Document.SelectItem($window.Document.Folder.ParseName($name), 1 + 4 + 8 + 16)
[void](New-Object -ComObject WScript.Shell).AppActivate($window.LocationName)
Start-Sleep 1
[System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
for ($i = 0; $i -lt 20 -and -not (Get-Process tomada-desktop -ea 0); $i++) { Start-Sleep -Milliseconds 500 }
"Enter on $name in Explorer's window '$($window.LocationName)'; Tomada runs: $([bool](Get-Process tomada-desktop -ea 0)), started by $((Get-Process -Id (Get-CimInstance Win32_Process -Filter "Name='tomada-desktop.exe'" | Select-Object -First 1).ParentProcessId -ea 0).Name)"
$window.Quit()
