# Tries the signing on a kit with a certificate made for this run only, which nothing outside this machine trusts. For
# GitHub's machines: it adds that certificate to the machine's trusted ones and installs Tomada.
param([Parameter(Mandatory)][string]$Kit)
$ErrorActionPreference = "Stop"
if ($env:GITHUB_ACTIONS -ne "true") { throw "only for a machine that is thrown away afterwards" }
$here = $PSScriptRoot
$Kit = (Resolve-Path $Kit).Path

$certificate = New-SelfSignedCertificate -Type CodeSigningCert -Subject "CN=Tomada signing test, not a publisher" -CertStoreLocation Cert:\CurrentUser\My -NotAfter (Get-Date).AddDays(2)
$file = Join-Path $env:RUNNER_TEMP "test.cer"
Export-Certificate -Cert $certificate -FilePath $file | Out-Null
Import-Certificate -FilePath $file -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
$by = $certificate.Thumbprint

# The check must find what isn't signed.
$found = $false
try { & "$here\check-signatures.ps1" -Path "$Kit\files" -Thumbprint $by } catch { $found = $true; "As it should: $_" }
if (-not $found) { throw "the check let unsigned programs pass" }

# What the programs say of themselves before; afterwards it must be the same. The agent host carries its code at the
# end of its file or in a section of it, which signing could break.
function Get-Words($folder) {
  foreach ($command in "ffmpeg.exe -version", "ffprobe.exe -version", "tomada-mcp.exe --root .", "tomada-agent.exe") {
    $name, $rest = $command -split " "
    $program = Get-ChildItem $folder -Filter "$($name -replace '\.exe$')*.exe" | Select-Object -First 1
    $start = New-Object Diagnostics.ProcessStartInfo $program.FullName, "$rest"
    $start.UseShellExecute = $false; $start.RedirectStandardInput = $true; $start.RedirectStandardOutput = $true; $start.RedirectStandardError = $true
    $start.WorkingDirectory = $env:RUNNER_TEMP
    $process = [Diagnostics.Process]::Start($start)
    $errors = $process.StandardError.ReadToEndAsync()
    $process.StandardInput.WriteLine('{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"signing test","version":"1"}}}')
    $process.StandardInput.Close()
    $words = $process.StandardOutput.ReadToEndAsync()
    if (-not $process.WaitForExit(60000)) { $process.Kill(); throw "$name didn't end" }
    "$name ended with $($process.ExitCode): $(($words.Result + $errors.Result).Trim())"
  }
}
$before = Get-Words "$Kit\files"
$before | ForEach-Object { $_.Substring(0, [Math]::Min(160, $_.Length)) }

$out = Join-Path $env:RUNNER_TEMP "signed"
& "$here\sign-kit.ps1" -Kit $Kit -Thumbprint $by -Out $out

# As a person gets it: installed, with the uninstaller it wrote.
$installer = (Get-ChildItem "$out\*.exe").FullName
$installed = Join-Path $env:LOCALAPPDATA "Tomada"
$process = Start-Process $installer "/S" -Wait -PassThru
if ($process.ExitCode) { throw "the signed installer ended with $($process.ExitCode)" }
"`nInstalled:"
& "$here\check-signatures.ps1" -Path $installed -Thumbprint $by
foreach ($name in "tomada-desktop", "tomada-mcp", "tomada-agent", "ffmpeg", "ffprobe", "uninstall") {
  if (-not (Test-Path "$installed\$name.exe")) { throw "$name.exe wasn't installed" }
}
$after = Get-Words $installed
if (Compare-Object $before $after) { throw "a program says something else once it is signed: $($after -join "`n")" }
"The programs say the same as before."
