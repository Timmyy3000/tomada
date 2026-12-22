# Makes the signing kit: all it takes to pack the installer again, on another PC, with signed files inside. The files
# are the ones in the installer that was just built and tested, taken out of it. GitHub runs this after the build, in
# desktop/. What is done with it: sign-release.ps1.
param(
  [Parameter(Mandatory)][string]$Installer,
  [Parameter(Mandatory)][string]$Nsis, # target/release/nsis/x64, where Tauri left the script it gave to NSIS
  [Parameter(Mandatory)][string]$Out,
  [Parameter(Mandatory)][string]$Commit
)
$ErrorActionPreference = "Stop"
$sevenZip = "$env:ProgramFiles\7-Zip"
$tools = Get-ChildItem "$env:LOCALAPPDATA\tauri" -Directory -Filter "NSIS-*" | Where-Object { Test-Path "$($_.FullName)\Bin\makensis.exe" }
if (@($tools).Count -ne 1) { throw "expected one NSIS in Tauri's folder, found $(@($tools).Count)" }

New-Item -ItemType Directory -Path $Out, "$Out\files", "$Out\plugins", "$Out\src", "$Out\7zip" | Out-Null
$Out = (Resolve-Path $Out).Path
Copy-Item -Recurse $tools.FullName "$Out\nsis"
Copy-Item "$sevenZip\7z.exe", "$sevenZip\7z.dll", "$sevenZip\License.txt" "$Out\7zip"
Copy-Item -Recurse "$Nsis\*" "$Out\src" -Exclude "nsis-output.exe", "Plugins"

# The app is patched for its kind of installer while it is packed, and put back afterwards: only the installer has it.
$packed = Join-Path ([IO.Path]::GetTempPath()) "packed-$PID"
& "$sevenZip\7z.exe" x $Installer "-o$packed" -y | Out-Null
if ($LASTEXITCODE) { throw "7-Zip couldn't unpack the installer" }

# Every full path in the script becomes one in the kit.
$script = "$Out\src\installer.nsi"
$text = [IO.File]::ReadAllText($script)
foreach ($path in [regex]::Matches($text, '"([A-Za-z]:\\[^"]+)"') | ForEach-Object { $_.Groups[1].Value } | Sort-Object -Unique) {
  $leaf = Split-Path $path -Leaf
  if ($text -match "!define TAURIDIR `"$([regex]::Escape($path))`"") { $to = "src" }
  elseif (Test-Path $path -PathType Container) {
    Copy-Item "$path\*.dll" "$Out\plugins"
    $to = "plugins"
  }
  elseif ($leaf -like "*.nsh") {
    Copy-Item $path "$Out\src\$leaf" -Force
    $to = "src\$leaf"
  }
  else {
    if (Test-Path "$Out\files\$leaf") { throw "two files are called $leaf" }
    $main = $text -match "!define MAINBINARYSRCPATH `"$([regex]::Escape($path))`""
    Copy-Item $(if ($main) { "$packed\$leaf" } else { $path }) "$Out\files\$leaf"
    $to = "files\$leaf"
  }
  $text = $text.Replace("`"$path`"", "`"`${KIT}\$to`"")
}
if ($text -match '[A-Za-z]:\\\w') { throw "the script still names a folder of this machine: $($Matches[0])" }
[IO.File]::WriteAllText($script, $text, (New-Object Text.UTF8Encoding $true))

# The files that go in must be the ones that are in the installer.
$inside = @{}
Get-ChildItem $packed -Recurse -File | ForEach-Object { $inside[(Get-FileHash $_.FullName).Hash] = $_.Name }
foreach ($file in Get-ChildItem "$Out\files" -File) {
  if (-not $inside[(Get-FileHash $file.FullName).Hash]) { throw "$($file.Name) isn't in the installer as it is here" }
}

$root = $Out.Length + 1
$hashes = [ordered]@{}
Get-ChildItem $Out -Recurse -File | Sort-Object FullName | ForEach-Object { $hashes[$_.FullName.Substring($root)] = (Get-FileHash $_.FullName).Hash.ToLower() }
[ordered]@{
  installer = Split-Path $Installer -Leaf
  sha256    = (Get-FileHash $Installer).Hash.ToLower()
  commit    = $Commit
  files     = $hashes
} | ConvertTo-Json -Depth 3 | Set-Content "$Out\kit.json" -Encoding utf8
"A kit of $($hashes.Count) files for $(Split-Path $Installer -Leaf)"
