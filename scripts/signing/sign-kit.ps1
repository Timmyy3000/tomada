# Signs everything in a kit (make-kit.ps1), packs the installer again and checks it. The certificate is one that Windows
# shows in the user's own store, also when its key is on a card or, with SimplySign Desktop, in Certum's cloud.
param(
  [Parameter(Mandatory)][string]$Kit,
  [Parameter(Mandatory)][string]$Thumbprint,
  [Parameter(Mandatory)][string]$Out,
  [string]$Timestamp = "http://time.certum.pl"
)
$ErrorActionPreference = "Stop"
$Kit = (Resolve-Path $Kit).Path
$here = $PSScriptRoot

$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue | Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $signtool) { throw "signtool.exe isn't here. Install the Windows SDK (its part 'Windows SDK Signing Tools for Desktop Apps')." }

$about = Get-Content "$Kit\kit.json" -Raw -Encoding utf8 | ConvertFrom-Json
$known = @{}
foreach ($file in $about.files.PSObject.Properties) {
  $known[$file.Name] = $true
  if ((Get-FileHash -LiteralPath "$Kit\$($file.Name)").Hash -ne $file.Value) { throw "$($file.Name) isn't the file GitHub put in the kit. Unpack the kit again." }
}
$extra = Get-ChildItem $Kit -Recurse -File | Where-Object { $_.FullName -ne "$Kit\kit.json" -and -not $known[$_.FullName.Substring($Kit.Length + 1)] }
if ($extra) { throw "the kit has files GitHub didn't put there: $($extra.Name -join ', ')" }

function Invoke-Sign([string[]]$files) {
  foreach ($try in 1..3) {
    & $signtool.FullName sign /sha1 $Thumbprint /fd sha256 /tr $Timestamp /td sha256 /d "Tomada" $files | Out-Host
    if (-not $LASTEXITCODE) { return }
    # The timestamp server is the part that can be away for a moment.
    if ($try -lt 3) { Start-Sleep -Seconds 10 }
  }
  throw "signing failed. With SimplySign Desktop: is it signed in, and is the certificate's thumbprint right?"
}

# What we ship, and the libraries NSIS unpacks while it installs. Microsoft's own WebView2 setup is signed already.
$plugins = "$Kit\nsis\Plugins\x86-unicode"
$programs = Get-ChildItem "$Kit\files\*.exe", "$Kit\files\*.dll", "$Kit\plugins\*.dll", "$plugins\*.dll" | Where-Object { (Get-AuthenticodeSignature $_.FullName).Status -ne "Valid" }
Invoke-Sign $programs.FullName

# The uninstaller only exists while NSIS packs. It is signed there, and a copy kept for the check.
$one = @(
  "@echo off"
  "`"$($signtool.FullName)`" sign /sha1 $Thumbprint /fd sha256 /tr $Timestamp /td sha256 /d Tomada %1 || exit /b 1"
  "copy /y %1 `"$Kit\uninstall.exe`" >nul || exit /b 1"
)
[IO.File]::WriteAllLines("$Kit\src\sign-uninstaller.cmd", $one)
$script = "$Kit\src\installer.nsi"
$text = [IO.File]::ReadAllText($script)
$before = '!define UNINSTALLERSIGNCOMMAND ""'
if (-not $text.Contains($before)) { throw "the script has no place for signing the uninstaller" }
$text = $text.Replace($before, '!define UNINSTALLERSIGNCOMMAND "yes"').Replace("!uninstfinalize '`${UNINSTALLERSIGNCOMMAND}'", "!uninstfinalize 'call `"`${KIT}\src\sign-uninstaller.cmd`" `"%1`"'")
[IO.File]::WriteAllText($script, $text, (New-Object Text.UTF8Encoding $true))

Push-Location "$Kit\src"
try {
  & "$Kit\nsis\Bin\makensis.exe" -V2 -INPUTCHARSET UTF8 -OUTPUTCHARSET UTF8 "-DKIT=$Kit" installer.nsi | Out-Host
  if ($LASTEXITCODE) { throw "NSIS couldn't pack the installer" }
} finally { Pop-Location }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$installer = Join-Path (Resolve-Path $Out).Path $about.installer
Move-Item "$Kit\src\nsis-output.exe" $installer -Force
Invoke-Sign $installer

# Not what went in, but what comes out of the finished installer.
$unpacked = "$Kit\unpacked"
& "$Kit\7zip\7z.exe" x $installer "-o$unpacked" -y "-x!uninstall.exe" | Out-Null
if ($LASTEXITCODE) { throw "7-Zip couldn't unpack the signed installer" }
& "$here\check-signatures.ps1" -Path $unpacked, "$Kit\uninstall.exe", $installer -Thumbprint $Thumbprint | Out-Host

$hash = (Get-FileHash $installer).Hash.ToLower()
[IO.File]::WriteAllText((Join-Path (Split-Path $installer) "SHA256SUMS.txt"), "$hash  $($about.installer)`n")
"$($about.installer) is signed. SHA-256 $hash"
