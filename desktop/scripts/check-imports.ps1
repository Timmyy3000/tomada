# Lists the DLLs each program imports, and fails on any that a fresh Windows doesn't ship.
# Usage: ./scripts/check-imports.ps1 app.exe, engine.exe
param([Parameter(Mandatory)][string[]]$Programs)
$ErrorActionPreference = "Stop"

$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$dumpbin = & $vswhere -latest -products * -find "VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" | Select-Object -Last 1
if (-not $dumpbin) { throw "dumpbin wasn't found" }

# Visual C++'s own libraries. A PC with its redistributable has them in System32, so finding one there proves nothing.
$redistributable = "^(vcruntime|msvcp|msvcr\d|concrt|vcomp|vccorlib|mfc\d|atl\d)"
$bad = @()
foreach ($program in $Programs) {
  $name = Split-Path $program -Leaf
  $out = & $dumpbin /nologo /dependents $program
  if ($LASTEXITCODE) { throw "dumpbin couldn't read $program" }
  # Load-time and delay-load imports both.
  $dlls = @($out | ForEach-Object { if ($_ -match "^\s+(\S+\.(?:dll|drv))\s*$") { $Matches[1] } } | Sort-Object -Unique)
  if (-not $dlls) { throw "no imports were read from $program" }
  "${name}: $($dlls -join ', ')"
  foreach ($dll in $dlls) {
    $windows = $dll -match "^(api|ext)-ms-" -or (Test-Path (Join-Path $env:SystemRoot "System32\$dll"))
    if ($dll -match $redistributable -or -not $windows) { $bad += "$name needs $dll" }
  }
}
if ($bad) { throw "A fresh Windows doesn't have these: $($bad -join '; ')" }
"All of them come with Windows."
