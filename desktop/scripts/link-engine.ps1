<#
.SYNOPSIS
  Copy a built tomada-mcp.exe into src-tauri\binaries\ under the name Tauri's
  sidecar expects: tomada-mcp-<host target triple>.exe.

.EXAMPLE
  scripts\link-engine.ps1
  scripts\link-engine.ps1 -Engine C:\path\to\tomada-mcp.exe

  Default source: the engine built at the repo root with
  `cargo build --release --bin tomada-mcp` (..\target\release\tomada-mcp.exe), or,
  if that doesn't exist, the one windows-test.ps1 builds at the pinned commit
  (%LOCALAPPDATA%\Tomada\engine-build\target\release\tomada-mcp.exe).
  The pinned engine commit is in desktop\engine-pin.json. The copy is gitignored.
#>
[CmdletBinding()]
param(
  [string]$Engine,
  [string]$TargetTriple
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3

$desktop = Split-Path -Parent $PSScriptRoot
$srcTauri = Join-Path $desktop 'src-tauri'

if (-not $TargetTriple) {
  if (-not (Get-Command rustc -ErrorAction SilentlyContinue)) {
    throw 'rustc not found: install Rust with rustup first (https://rustup.rs).'
  }
  # Ask the host's own toolchain (src-tauri pins it) for the triple.
  Push-Location $srcTauri
  try {
    $hostLine = (& rustc -vV) | Where-Object { $_ -like 'host: *' } | Select-Object -First 1
  } finally {
    Pop-Location
  }
  if (-not $hostLine) { throw "couldn't read the host triple from rustc -vV" }
  $TargetTriple = $hostLine.Substring(6).Trim()
}

$ext = ''
if ($TargetTriple -like '*windows*') { $ext = '.exe' }

if (-not $Engine) {
  $Engine = Join-Path (Split-Path -Parent $desktop) "target\release\tomada-mcp$ext"
  $pinnedBuild = Join-Path $env:LOCALAPPDATA "Tomada\engine-build\target\release\tomada-mcp$ext"
  if (-not (Test-Path -LiteralPath $Engine -PathType Leaf) -and $env:LOCALAPPDATA -and (Test-Path -LiteralPath $pinnedBuild -PathType Leaf)) {
    $Engine = $pinnedBuild
  }
}
if (-not (Test-Path -LiteralPath $Engine -PathType Leaf)) {
  throw "Engine not found: $Engine`nBuild it at the repo root: cargo build --release --bin tomada-mcp"
}

$binaries = Join-Path $srcTauri 'binaries'
New-Item -ItemType Directory -Force -Path $binaries | Out-Null
$dest = Join-Path $binaries "tomada-mcp-$TargetTriple$ext"
Copy-Item -LiteralPath $Engine -Destination $dest -Force
# The copy keeps the engine's own date. Going back to an older engine would then look unchanged to cargo, which
# would leave the newer one beside the app.
(Get-Item -LiteralPath $dest).LastWriteTime = Get-Date
$pin = Get-Content -Raw -LiteralPath (Join-Path $desktop 'engine-pin.json') | ConvertFrom-Json
Write-Host "linked $Engine"
Write-Host "    -> $dest"
Write-Host "    this desktop expects engine $($pin.engineCommit.Substring(0, 12)), contract $($pin.contractVersion)"
