# Lists every Windows program and library in these folders and files, and fails unless each has a valid, timestamped
# signature, by the certificate that is named or by Microsoft.
param([Parameter(Mandatory)][string[]]$Path, [Parameter(Mandatory)][string]$Thumbprint)
$ErrorActionPreference = "Stop"

function Test-Program($file) {
  $stream = [IO.File]::OpenRead($file)
  try { return $stream.ReadByte() -eq 0x4D -and $stream.ReadByte() -eq 0x5A } finally { $stream.Dispose() }
}

$programs = @(Get-ChildItem $Path -Recurse -File | Where-Object { Test-Program $_.FullName })
if (-not $programs) { throw "no programs were found in $($Path -join ', ')" }
$bad = @()
foreach ($program in $programs) {
  $signature = Get-AuthenticodeSignature -LiteralPath $program.FullName
  $by = $signature.SignerCertificate
  $why = if ($signature.Status -ne "Valid") { "$($signature.Status)" }
  elseif ($by.Thumbprint -ne $Thumbprint -and $by.Subject -notmatch "O=Microsoft Corporation,") { "signed by someone else" }
  elseif (-not $signature.TimeStamperCertificate) { "no timestamp" }
  "{0,-34} {1,-12} {2}" -f $program.Name, $(if ($why) { "BAD: $why" } else { "signed" }), $by.Subject
  if ($why) { $bad += "$($program.Name) ($why)" }
}
if ($bad) { throw "$($bad.Count) of $($programs.Count) aren't signed as they should be: $($bad -join ', ')" }
"All $($programs.Count) are signed."
