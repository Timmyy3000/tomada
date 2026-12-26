# The downloaded installer opened as a person opens it: Windows' warning, and the installer's windows.
. .\try\common.ps1
$src = (Get-ChildItem C:\in -Recurse -Filter *setup.exe | Select-Object -First 1); New-Item -ItemType Directory -Force C:\Downloads | Out-Null; $f = "C:\Downloads\$($src.Name)"; Copy-Item $src.FullName $f
Set-Content $f -Stream Zone.Identifier "[ZoneTransfer]`r`nZoneId=3`r`nReferrerUrl=https://github.com/`r`nHostUrl=https://github.com/"
Set-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer' SmartScreenEnabled Warn
New-Item 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' -Force -ea 0 | Out-Null; Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' EnableSmartScreen 1; Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' ShellSmartScreenLevel Warn
Start-Process explorer.exe $f; Start-Sleep 12; Shot 'warning-1'; [System.Windows.Forms.SendKeys]::SendWait('{TAB}'); Start-Sleep 1; [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep 2; Shot 'warning-2'
Get-Process smartscreen, *Tomada* -ea 0 | Stop-Process -Force -ea 0; Start-Sleep 2; Unblock-File $f; Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' EnableSmartScreen 0; Set-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer' SmartScreenEnabled Off
Start-Process $f; Start-Sleep 6; Shot 'setup-1'
foreach ($i in 2..8) { [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep $(if ($i -ge 4) { 9 } else { 2 }); Shot "setup-$i"; Get-Process *omada* | % { "$i $($_.Name) $($_.MainWindowTitle)" } }
