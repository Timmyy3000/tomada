# uninstall.ps1: what uninstalling takes away and what it leaves, case by case, with the installed program itself.
$A = "$env:LOCALAPPDATA\Tomada"; $C = "$A\copies"; $setup = "C:\in\new-setup.exe"; $bad = 0
function check($what, $ok, $more = "") { if (-not $ok) { $script:bad++ }; "{0} {1} {2}" -f $(if ($ok) { "good " } else { "WRONG" }), $what, $more }
function install($a) { (Start-Process $setup -ArgumentList $a -Wait -PassThru).ExitCode }
# As Windows' own list of programs calls it, quietly. It goes on from a copy of itself in the temp folder: until that is through.
function remove { $p = Start-Process "$A\uninstall.exe" -ArgumentList "/S" -Wait -PassThru; for ($i = 0; $i -lt 60 -and (Get-Process Un_*, Au_* -ea 0); $i++) { Start-Sleep -Milliseconds 500 }; Start-Sleep 1; $p.ExitCode }
function fill { New-Item -ItemType Directory -Force $C, "$A\models" | Out-Null; foreach ($n in "a.copies", "b.copies", "c.1234.tmp") { Set-Content "$C\$n" "a picture" }; Set-Content "$A\models\model.bin" "a model"; Set-Content "$A\copies.txt" "beside it" }
function neighbours { (Test-Path "$A\models\model.bin") -and (Test-Path "$A\copies.txt") -and (Test-Path $toma) -and (Test-Path $records) -and (Test-Path $page) }
$toma = "$env:USERPROFILE\Documents\Tomada\From-060.toma"; $records = "$env:APPDATA\Tomada\records.txt"; $page = "$env:LOCALAPPDATA\dev.tomada.desktop\settings.txt"
foreach ($f in $records, $page) { New-Item -ItemType Directory -Force (Split-Path $f) | Out-Null; Set-Content $f "kept" }
check "installed" ((install "/S") -eq 0); fill
check "installing over the top keeps the copies" ((install "/S") -eq 0 -and @(Get-ChildItem $C).Count -eq 3)
check "an update as the app makes it keeps them" ((install "/P /UPDATE") -eq 0 -and @(Get-ChildItem $C).Count -eq 3)
# The setup window's "Uninstall before installing", with the very words it uses.
$p = Start-Process "$A\uninstall.exe" -ArgumentList "/P _?=$A" -Wait -PassThru
check "the old version uninstalled by the setup window first: they stay" ($p.ExitCode -eq 0 -and -not (Test-Path "$A\tomada-mcp.exe") -and @(Get-ChildItem $C).Count -eq 3) "exit $($p.ExitCode)"
check "and the new one goes in after it" ((install "/S") -eq 0 -and (Test-Path "$A\tomada-mcp.exe") -and @(Get-ChildItem $C).Count -eq 3)
$x = remove; check "uninstalling takes the copies" ($x -eq 0 -and -not (Test-Path $C) -and -not (Test-Path "$A\tomada-mcp.exe")) "exit $x"; check "   and nothing beside them" (neighbours) ((Get-ChildItem $A -Recurse -File -ea 0 | % { $_.FullName.Substring($A.Length) }) -join " ")
[void](install "/S"); fill; $h = [IO.File]::Open("$C\a.copies", "Open", "Read", "None")
$x = remove; check "one in use: the uninstall goes through, that one stays, the others go" ($x -eq 0 -and -not (Test-Path "$A\tomada-mcp.exe") -and (Test-Path "$C\a.copies") -and @(Get-ChildItem $C).Count -eq 1) "exit $x"; $h.Close(); Remove-Item $C -Recurse
foreach ($kind in "Junction", "SymbolicLink") {
  [void](install "/S"); fill; Remove-Item $C -Recurse; $t = "C:\elsewhere-$kind"; New-Item -ItemType Directory -Force "$t\deeper" | Out-Null; foreach ($n in "mine.copies", "mine.tmp", "deeper\film.copies") { Set-Content "$t\$n" "somebody's own" }
  New-Item -ItemType $kind -Path $C -Target $t | Out-Null
  $x = remove; check "$kind in its place: the link goes, what it leads to is untouched" ($x -eq 0 -and -not (Test-Path $C) -and -not (Get-Item $C -Force -ea 0) -and @(Get-ChildItem $t -Recurse -File).Count -eq 3) "exit $x"; check "   and nothing beside it" (neighbours)
}
[void](install "/S"); fill; New-Item -ItemType Directory "$C\somebodys" | Out-Null; Set-Content "$C\somebodys\a.copies" "own"; Set-Content "$C\notes.txt" "own"
$x = remove; check "what isn't the engine's stays, in the folder too" ($x -eq 0 -and (Test-Path "$C\somebodys\a.copies") -and (Test-Path "$C\notes.txt") -and -not (Test-Path "$C\a.copies")); Remove-Item $C -Recurse
Remove-Item "$A\models", "$A\copies.txt" -Recurse; [void](install "/S"); $x = remove; check "without any copies, and with nothing else there: the folder itself goes" ($x -eq 0 -and -not (Test-Path $A)) "exit $x"
if ($bad) { "$bad WRONG"; exit 1 } else { "all good" }
