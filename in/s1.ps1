# s1.ps1 <setup> <label>: install silently and say what is there.
param($setup,$label) $o="C:\out\install-$label.txt"; $t=Get-Date; $p=Start-Process $setup -ArgumentList '/S' -PassThru; $null=$p.WaitForExit(100000)
"exit $($p.ExitCode) in $([int]((Get-Date)-$t).TotalSeconds) s" | Out-File $o -Encoding utf8
Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*,HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*,HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\* -ea 0 | ? DisplayName -match 'Tomada|WebView' | % { "$($_.DisplayName) $($_.DisplayVersion) $($_.InstallLocation)" } | Out-File $o -Append -Encoding utf8
Get-ChildItem $env:LOCALAPPDATA\Tomada -Recurse -File -ea 0 | % { "$($_.Length) $($_.Name)" } | Out-File $o -Append -Encoding utf8
"toma opens with: " + (Get-ItemProperty HKCU:\Software\Classes\.toma -ea 0).'(default)' | Out-File $o -Append -Encoding utf8
