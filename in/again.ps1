# again.ps1: install and uninstall over and over, at once after installing and after a rest: does the program itself ever stay, for how long, and who holds it.
$A = "$env:LOCALAPPDATA\Tomada"; $exe = "$A\tomada-desktop.exe"; $stays = 0
"Defender: real-time $((Get-MpComputerStatus -ea 0).RealTimeProtectionEnabled)"
foreach ($rest in 0, 0, 0, 0, 0, 0, 15, 15, 15, 15) {
  [void](Start-Process C:\in\new-setup.exe -ArgumentList "/S" -Wait -PassThru); New-Item -ItemType Directory -Force "$A\models" | Out-Null; Set-Content "$A\models\model.bin" "a model"
  Start-Sleep $rest
  $p = Start-Process "$A\uninstall.exe" -ArgumentList "/S" -Wait -PassThru; for ($i = 0; $i -lt 120 -and (Get-Process Un_*, Au_* -ea 0); $i++) { Start-Sleep -Milliseconds 250 }
  $t = Get-Date; $first = Test-Path $exe; $open = "-"; if ($first) { $stays++; try { $h = [IO.File]::Open($exe, "Open", "Read", "ReadWrite,Delete"); $h.Close(); $open = "can be opened: really there" } catch { $open = $_.Exception.InnerException.Message } }
  $who = (Get-Process tomada* -ea 0 | % Name) -join ","; for ($i = 0; $i -lt 60 -and (Test-Path $exe); $i++) { Start-Sleep -Milliseconds 500 }
  "AGAIN after $rest s: exit $($p.ExitCode); the program there right after: $first; $open; running: $who; there after $([int]((Get-Date) - $t).TotalMilliseconds) ms: $(Test-Path $exe); left: $((Get-ChildItem $A -Recurse -File -ea 0 | % Name) -join ' ')"
}
"AGAIN stayed in $stays of 10"
