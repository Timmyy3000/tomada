<#
.SYNOPSIS
  Build and launch the Tomada desktop app against the pinned engine, on Windows.

.DESCRIPTION
  Runs in your existing clone of the Tomada repo; it never clones anything.
  The desktop and the engine live in the same repo, so:

    - the desktop is this checkout. -DesktopRef moves it to a pinned commit
      (detached). It refuses if you have uncommitted changes to tracked files.
    - the engine is built from the pinned commit in a detached git worktree of
      this same clone, by default %LOCALAPPDATA%\Tomada\engine-build, with its
      own cargo cache so later runs are incremental.

  Steps: check tools, check out the pair, build the engine (release, the repo's
  Rust 1.91.1 pin), run the engine smoke test, check the engine's contract
  version against desktop\engine-pin.json, link the engine as the Tauri
  sidecar, bun install --frozen-lockfile, then `bun run tauri dev` (or
  `tauri build` with -Build).

  The tester workspace, Documents\Tomada, is created if missing and is
  never deleted, cleaned or moved. It is the only workspace supported for now:
  the script stops on any other -Workspace.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File desktop\scripts\windows-test.ps1
  powershell -ExecutionPolicy Bypass -File desktop\scripts\windows-test.ps1 -DesktopRef origin/feat/desktop-ui
  powershell -ExecutionPolicy Bypass -File desktop\scripts\windows-test.ps1 -EngineRef a060d6be5ce8 -SkipSmoke -Build
#>
[CmdletBinding()]
param(
  # Commit, tag or branch for the desktop (this checkout). Empty: keep the current commit.
  [string]$DesktopRef = '',
  # Commit or tag for the engine. Empty: engineCommit from desktop\engine-pin.json.
  [string]$EngineRef = '',
  # Tester workspace. Only <Documents>\Tomada (the default) is supported for now.
  [string]$Workspace = '',
  # Where the engine worktree lives.
  [string]$EngineDir = (Join-Path $env:LOCALAPPDATA 'Tomada\engine-build'),
  # Build this checkout of the engine as it is, uncommitted changes included, instead of -EngineRef in -EngineDir.
  [string]$EngineSource = '',
  # Only build and test the engine, then put it in this folder with an engine.json that says what it is. Nothing is
  # linked or launched, and the tester workspace isn't touched. scripts\tomada-dev.ps1 uses this.
  [string]$EngineOut = '',
  # Skip the engine smoke test (scripts\engine_smoke.py at the engine commit, 25 checks).
  [switch]$SkipSmoke,
  # Build a release bundle with `tauri build` instead of running `tauri dev`.
  [switch]$Build,
  # Do everything except launch the app.
  [switch]$NoLaunch,
  # Internal: set when the script re-runs itself after checking out a new desktop commit.
  [switch]$Relaunched
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3

$MinBun = [version]'1.5.0'
$Desktop = Split-Path -Parent $PSScriptRoot
$Repo = Split-Path -Parent $Desktop

function Step([string]$Text) { Write-Host ''; Write-Host "==> $Text" -ForegroundColor Cyan }
function Info([string]$Text) { Write-Host "    $Text" }
function Fail([string]$Text) { Write-Host ''; Write-Host "STOP: $Text" -ForegroundColor Red; exit 1 }

# Run a native command without PowerShell 5.1 turning stderr into errors; fail on a non-zero exit.
function Native {
  param([Parameter(Mandatory)][string]$What, [Parameter(Mandatory)][scriptblock]$Block)
  $old = $ErrorActionPreference
  $ErrorActionPreference = 'Continue'
  try { & $Block } finally { $ErrorActionPreference = $old }
  if ($LASTEXITCODE -ne 0) { Fail "$What failed (exit code $LASTEXITCODE). The output above has the details." }
}
function NativeOut {
  param([Parameter(Mandatory)][scriptblock]$Block)
  $old = $ErrorActionPreference
  $ErrorActionPreference = 'Continue'
  try { return (& $Block 2>$null) } finally { $ErrorActionPreference = $old }
}
# A simple function (no param block), so flags like --porcelain reach git untouched.
function RepoGit { $gitArgs = $args; NativeOut { & git -C $Repo @gitArgs } }

function Full([string]$Path) { return [System.IO.Path]::GetFullPath($Path).TrimEnd('\', '/') }
function IsInside([string]$Child, [string]$Parent) {
  $c = Full $Child; $p = Full $Parent
  return ($c -ieq $p) -or $c.StartsWith($p + '\', [System.StringComparison]::OrdinalIgnoreCase)
}

function ToolchainChannel([string]$Dir) {
  $file = Join-Path $Dir 'rust-toolchain.toml'
  if (-not (Test-Path -LiteralPath $file)) { return $null }
  $m = Select-String -LiteralPath $file -Pattern '^\s*channel\s*=\s*"([^"]+)"' | Select-Object -First 1
  if ($m) { return $m.Matches[0].Groups[1].Value }
  return $null
}
function EnsureToolchain([string]$Dir) {
  $channel = ToolchainChannel $Dir
  if ($channel) { Native "rustup toolchain install $channel" { & rustup toolchain install $channel --profile minimal --no-self-update } }
  Push-Location $Dir
  try { $v = NativeOut { & rustc -V } } finally { Pop-Location }
  return $v
}

# --- tools --------------------------------------------------------------------
Step 'Checking tools'
foreach ($tool in 'git', 'rustup', 'cargo', 'rustc', 'bun') {
  if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { Fail "$tool is not on PATH. See desktop\README.md, 'Desktop with the engine (Windows)'." }
}
$bunText = ((NativeOut { & bun --version }) | Select-Object -First 1)
$bunVersion = $null
if ($bunText -match '^(\d+\.\d+\.\d+)') { $bunVersion = [version]$Matches[1] }
if (-not $bunVersion -or $bunVersion -lt $MinBun) {
  Fail "Bun $bunText is too old: this repo's bun.lock needs Bun $MinBun or newer. Run: bun upgrade"
}
Info "bun $bunText"

$ffmpeg = $env:TOMADA_FFMPEG
if (-not $ffmpeg) { $c = Get-Command ffmpeg -ErrorAction SilentlyContinue; if ($c) { $ffmpeg = $c.Source } }
$ffprobe = $env:TOMADA_FFPROBE
if (-not $ffprobe) { $c = Get-Command ffprobe -ErrorAction SilentlyContinue; if ($c) { $ffprobe = $c.Source } }
if (-not $ffmpeg -or -not (Test-Path -LiteralPath $ffmpeg)) { Fail 'ffmpeg not found. Put ffmpeg on PATH or set TOMADA_FFMPEG to the full path of ffmpeg.exe.' }
if (-not $ffprobe -or -not (Test-Path -LiteralPath $ffprobe)) { Fail 'ffprobe not found. Put ffprobe on PATH or set TOMADA_FFPROBE to the full path of ffprobe.exe.' }
$ffmpegVersion = (NativeOut { & $ffmpeg -hide_banner -version }) | Select-Object -First 1
Info "ffmpeg  $ffmpeg ($ffmpegVersion)"
Info "ffprobe $ffprobe"
if ($env:TOMADA_ADAPTER) { Info "TOMADA_ADAPTER=$env:TOMADA_ADAPTER" }

# --- desktop checkout --------------------------------------------------------
Step 'Desktop checkout'
if ($DesktopRef -and -not $Relaunched) {
  Native 'git fetch' { & git -C $Repo fetch --quiet origin }
  $target = (RepoGit rev-parse --verify --quiet "$DesktopRef^{commit}")
  if (-not $target) { Fail "Desktop ref '$DesktopRef' not found. Try origin/<branch> or a full commit SHA." }
  $current = (RepoGit rev-parse HEAD)
  if ($target -ne $current) {
    $dirty = RepoGit status --porcelain --untracked-files=no
    if ($dirty) { Fail "This checkout has uncommitted changes to tracked files. Commit or stash them, then re-run.`n$($dirty -join "`n")" }
    Native "git checkout $target" { & git -C $Repo checkout --quiet --detach $target }
    # Re-run the script as it exists at the new commit.
    Info "checked out $target; re-running this script from that commit"
    $argList = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $PSCommandPath, '-Relaunched')
    foreach ($k in $PSBoundParameters.Keys) {
      if ($k -eq 'DesktopRef' -or $k -eq 'Relaunched') { continue }
      $v = $PSBoundParameters[$k]
      if ($v -is [System.Management.Automation.SwitchParameter]) { if ($v.IsPresent) { $argList += "-$k" } }
      else { $argList += "-$k"; $argList += [string]$v }
    }
    $shell = (Get-Process -Id $PID).Path
    & $shell @argList
    exit $LASTEXITCODE
  }
}
$desktopSha = RepoGit rev-parse HEAD
$desktopDirty = [bool](RepoGit status --porcelain --untracked-files=no)
Info "desktop $desktopSha$(if ($desktopDirty) { ' (with uncommitted changes)' })"

$pin = Get-Content -Raw -LiteralPath (Join-Path $Desktop 'engine-pin.json') | ConvertFrom-Json
if (-not $EngineRef) { $EngineRef = $pin.engineCommit }
Info "pin     engine $($pin.engineCommit), contract $($pin.contractVersion)"

# --- workspace (never deleted) ------------------------------------------------
if (-not $EngineOut) {
Step 'Tester workspace'
$DefaultWorkspace = Full (Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'Tomada')
if (-not $Workspace) { $Workspace = $DefaultWorkspace }
$Workspace = Full $Workspace
# The app's file and media access is granted to the default workspace only.
if ($Workspace.TrimEnd('\', '/') -ine $DefaultWorkspace.TrimEnd('\', '/')) {
  Fail "Only the default workspace is supported for now: $DefaultWorkspace. The app can't open $Workspace until the desktop host grants access to other folders. Run again without -Workspace."
}
if ((IsInside $Workspace $Repo) -or (IsInside $Workspace $EngineDir)) {
  Fail "Workspace $Workspace is inside a checkout or build folder. Choose a folder outside both, e.g. Documents\Tomada."
}
New-Item -ItemType Directory -Force -Path (Join-Path $Workspace 'media') | Out-Null
Info "$Workspace (kept across updates; this script never deletes from it)"
}

# --- engine worktree -----------------------------------------------------------
Step 'Engine checkout'
if ($EngineSource) {
  $EngineDir = Full $EngineSource
  $engineSha = NativeOut { & git -C $EngineDir rev-parse HEAD }
  if (-not $engineSha -or -not (Test-Path -LiteralPath (Join-Path $EngineDir 'Cargo.toml'))) { Fail "$EngineDir isn't a checkout of the engine." }
} else {
Native 'git fetch' { & git -C $Repo fetch --quiet origin }
$engineSha = RepoGit rev-parse --verify --quiet "$EngineRef^{commit}"
if (-not $engineSha) { Fail "Engine ref '$EngineRef' not found in this clone after git fetch." }
$EngineDir = Full $EngineDir
$known = (RepoGit worktree list --porcelain) | Where-Object { $_ -like 'worktree *' } | ForEach-Object { Full $_.Substring(9) }
if ($known -contains $EngineDir) {
  $dirty = NativeOut { & git -C $EngineDir status --porcelain --untracked-files=no }
  if ($dirty) { Fail "The engine worktree $EngineDir has local changes to tracked files. Commit or discard them there first." }
  Native 'git checkout (engine)' { & git -C $EngineDir checkout --quiet --detach $engineSha }
} elseif (Test-Path -LiteralPath $EngineDir) {
  Fail "$EngineDir exists but isn't a worktree of this clone. Move it away or pass -EngineDir <empty folder>."
} else {
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $EngineDir) | Out-Null
  Native 'git worktree add' { & git -C $Repo worktree add --detach $EngineDir $engineSha }
}
}
$engineChanged = [bool](NativeOut { & git -C $EngineDir status --porcelain })
Info "engine  $engineSha$(if ($engineChanged) { ' (with uncommitted changes)' }) in $EngineDir"

# --- build the engine ----------------------------------------------------------
Step 'Building the engine (cargo build --release --bin tomada-mcp)'
$engineRustc = EnsureToolchain $EngineDir
Info "engine rustc:  $engineRustc"
Push-Location $EngineDir
try { Native 'engine build' { & cargo build --release --bin tomada-mcp } } finally { Pop-Location }
$engineTarget = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $EngineDir 'target' }
$engineExe = Join-Path $engineTarget 'release\tomada-mcp.exe'
if (-not (Test-Path -LiteralPath $engineExe)) { Fail "Build finished but $engineExe is missing." }

# --- smoke test ----------------------------------------------------------------
if ($SkipSmoke) {
  Step 'Engine smoke test skipped (-SkipSmoke)'
} else {
  Step 'Engine smoke test (scripts\engine_smoke.py)'
  $smoke = Join-Path $EngineDir 'scripts\engine_smoke.py'
  if (-not (Test-Path -LiteralPath $smoke)) {
    Info "scripts\engine_smoke.py doesn't exist at engine commit $($engineSha.Substring(0, 12)); continuing without it."
  } else {
    $py = $null
    if (Get-Command py -ErrorAction SilentlyContinue) { $py = 'py' } elseif (Get-Command python -ErrorAction SilentlyContinue) { $py = 'python' }
    if (-not $py) { Fail 'Python not found (py or python). Install Python 3, or re-run with -SkipSmoke.' }
    # The smoke test refuses an existing root, so each run gets a fresh one. Its full
    # output (stdout and stderr) is also saved next to it for core if it fails.
    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    $smokeRoot = "out\smoke-$stamp"
    $smokeLog = Join-Path $EngineDir "out\smoke-$stamp.log"
    New-Item -ItemType Directory -Force -Path (Join-Path $EngineDir 'out') | Out-Null
    Info "root $smokeRoot (in $EngineDir)"
    Push-Location $EngineDir
    try {
      $old = $ErrorActionPreference
      $ErrorActionPreference = 'Continue'
      try {
        # cmd merges stderr into stdout as plain text (PowerShell 5.1 would wrap it in error records).
        & cmd /c "$py scripts\engine_smoke.py --server `"$engineExe`" --root $smokeRoot --keep 2>&1" | Tee-Object -FilePath $smokeLog
        $smokeExit = $LASTEXITCODE
      } finally { $ErrorActionPreference = $old }
    } finally { Pop-Location }
    if ($smokeExit -ne 0) {
      Fail "Engine smoke test failed (exit code $smokeExit). Send the full output to core: $smokeLog`nThe smoke workspace is kept at $(Join-Path $EngineDir $smokeRoot)."
    }
    Info "smoke test passed; output in $smokeLog"
    # Removed here, not by the test (--keep): antivirus can hold a file for a moment, which isn't the engine failing.
    Remove-Item -LiteralPath (Join-Path $EngineDir $smokeRoot) -Recurse -Force -ErrorAction SilentlyContinue
  }
}

# --- contract handshake --------------------------------------------------------
Step 'Engine contract version'
$probeRoot = Join-Path $env:TEMP ('tomada-handshake-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $probeRoot | Out-Null
try {
  $init = '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"windows-test","version":"0"}}}'
  $lines = NativeOut { $init | & $engineExe --root $probeRoot --no-cache }
} finally {
  # Only the throwaway handshake folder created above; never the tester workspace.
  Remove-Item -LiteralPath $probeRoot -Recurse -Force -ErrorAction SilentlyContinue
}
$reply = $lines | Where-Object { $_ -like '{*' } | Select-Object -First 1
if (-not $reply) { Fail 'The engine did not answer initialize. Run it by hand to see the error: target\release\tomada-mcp.exe --root <folder>' }
$contract = $null
try { $contract = ($reply | ConvertFrom-Json).result.serverInfo.contract } catch { $contract = $null }
if (-not $contract) { Fail "The engine's initialize reply has no serverInfo.contract: $reply" }
Info "engine reports contract $contract; desktop expects $($pin.contractVersion)"
if ($EngineOut) {
  New-Item -ItemType Directory -Force -Path $EngineOut | Out-Null
  Copy-Item -LiteralPath $engineExe -Destination $EngineOut
  @{ commit = $engineSha; changed = $engineChanged; contract = $contract } | ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $EngineOut 'engine.json')
  Info "engine in $EngineOut"
  exit 0
}
if ($contract -ne $pin.contractVersion) {
  Fail "Contract mismatch: engine $contract, desktop expects $($pin.contractVersion). Use the engine commit in desktop\engine-pin.json, or update the pin."
}

# --- link the sidecar ------------------------------------------------------------
Step 'Linking the engine as the Tauri sidecar'
$hostRustc = EnsureToolchain (Join-Path $Desktop 'src-tauri')
Info "desktop rustc: $hostRustc"
& (Join-Path $PSScriptRoot 'link-engine.ps1') -Engine $engineExe

# --- JS deps -------------------------------------------------------------------------
Step 'bun install --frozen-lockfile'
Push-Location $Desktop
try { Native 'bun install' { & bun install --frozen-lockfile } } finally { Pop-Location }

# --- summary and launch --------------------------------------------------------------
Step 'Ready'
Info "desktop   $desktopSha$(if ($desktopDirty) { ' (with uncommitted changes)' })"
Info "engine    $engineSha"
Info "contract  $contract"
Info "rustc     engine: $engineRustc"
Info "          desktop: $hostRustc"
Info "bun       $bunText"
Info "ffmpeg    $ffmpeg"
Info "workspace $Workspace"
# The app reads this at start (VITE_ vars reach the UI build). For now it is always the default workspace.
$env:VITE_TOMADA_WORKSPACE = $Workspace
if ($NoLaunch) { exit 0 }

Push-Location $Desktop
try {
  if ($Build) {
    Step 'bun run tauri build'
    Native 'tauri build' { & bun run tauri build }
    Info "Bundles are in $(Join-Path $Desktop 'src-tauri\target\release\bundle')"
  } else {
    Step 'bun run tauri dev (close the app window to stop)'
    Native 'tauri dev' { & bun run tauri dev }
  }
} finally { Pop-Location }
