# Signs a draft release on your own PC, and puts the signed installer on it in place of the unsigned one:
#
#   powershell -ExecutionPolicy Bypass -File scripts\signing\sign-release.ps1 -Tag v0.3.0
#
# Before it: sign in to SimplySign Desktop, and `gh auth login` once. It never publishes. docs/install.md says more.
param(
  [Parameter(Mandatory)][ValidatePattern('^v\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$')][string]$Tag,
  [string]$Thumbprint,
  [string]$Repo = "Timmyy3000/tomada",
  [switch]$KeepLocal # sign and check, and leave the release alone
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$here = $PSScriptRoot
function Get-Api($path) {
  $answer = gh api $path
  if ($LASTEXITCODE) { throw "GitHub didn't answer for $path. Is ``gh auth login`` done?" }
  ($answer -join "`n") | ConvertFrom-Json
}
function Get-Draft {
  $found = @((Get-Api "repos/$Repo/releases?per_page=100") | Where-Object { $_.tag_name -eq $Tag })
  if ($found.Count -ne 1) { throw "$($found.Count) releases have the tag $Tag, expected one" }
  if (-not $found[0].draft) { throw "$Tag is already published; its files are never replaced" }
}

if (-not $Thumbprint) {
  $mine = @(Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date) })
  if ($mine.Count -ne 1) { throw "$($mine.Count) certificates for signing are in your store, expected one. Sign in to SimplySign Desktop, or name one with -Thumbprint." }
  $Thumbprint = $mine[0].Thumbprint
  "Signing as $($mine[0].Subject)"
}

Get-Draft
$work = Join-Path ([IO.Path]::GetTempPath()) "tomada-sign-$(Get-Random)"
New-Item -ItemType Directory $work | Out-Null
try {
  gh release download $Tag --repo $Repo --pattern SHA256SUMS.txt --dir $work
  if ($LASTEXITCODE) { throw "the draft has no SHA256SUMS.txt" }
  $drafted = ((Get-Content "$work\SHA256SUMS.txt") -split "\s+")[0]

  # The kit of the run that built what is on the draft: this repository's own, on the tag's commit.
  $commit = (Get-Api "repos/$Repo/commits/$Tag").sha
  $kits = (Get-Api "repos/$Repo/actions/artifacts?name=tomada-signing-kit&per_page=100").artifacts | Where-Object {
    -not $_.expired -and $_.workflow_run.head_sha -eq $commit -and $_.workflow_run.head_repository_id -eq $_.workflow_run.repository_id
  } | Sort-Object id -Descending
  $kit = $null
  foreach ($candidate in $kits) {
    $run = Get-Api "repos/$Repo/actions/runs/$($candidate.workflow_run.id)"
    if ($run.event -ne "push" -or $run.path -ne ".github/workflows/installer.yml" -or ($run.head_branch -ne $Tag -and $run.head_branch -notlike "release/*")) { continue }
    "Downloading the kit of $($run.html_url)"
    # Not `gh api > file`: Windows PowerShell would turn the bytes into text.
    $zip = "$work\kit.zip"
    Invoke-WebRequest "https://api.github.com/repos/$Repo/actions/artifacts/$($candidate.id)/zip" -Headers @{ Authorization = "Bearer $(gh auth token)" } -OutFile $zip -UseBasicParsing
    if ("sha256:" + (Get-FileHash $zip).Hash.ToLower() -ne $candidate.digest) { throw "the kit isn't the file GitHub has. Try again." }
    if (Test-Path "$work\kit") { Remove-Item -Recurse -Force "$work\kit" }
    Expand-Archive $zip "$work\kit"
    if ((Get-Content "$work\kit\kit.json" -Raw -Encoding utf8 | ConvertFrom-Json).sha256 -eq $drafted) { $kit = "$work\kit"; break }
  }
  if (-not $kit) { throw "no kit belongs to the installer on the draft (SHA-256 $drafted). Was it signed before?" }

  $out = Join-Path (Get-Location) "signed-$Tag"
  & "$here\sign-kit.ps1" -Kit $kit -Thumbprint $Thumbprint -Out $out
  if ($KeepLocal) { "The release is unchanged. The signed installer is in $out."; return }
  Get-Draft
  gh release upload $Tag "$out\Tomada_$($Tag.Substring(1))_x64-setup.exe" "$out\SHA256SUMS.txt" --clobber --repo $Repo
  if ($LASTEXITCODE) { throw "the upload failed. The signed installer is in $out." }
  "The draft $Tag has the signed installer now. Install it once from there, then publish it by hand."
} finally { Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue }
