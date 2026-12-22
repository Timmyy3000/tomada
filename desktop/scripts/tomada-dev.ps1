<#
.SYNOPSIS
  Tomada Dev: a second Tomada beside the released one, with its own identity, workspace and engine.

.DESCRIPTION
  Everything it builds is kept in one folder, -Root: a worktree of this clone for the app (app\), the engines, the
  build caches, logs and state.json, which names the current pair of engine and app and the one before it.

    start    Open Tomada Dev. If it's open already, bring its window to the front.
    update   Build and smoke test an engine, then switch to it and restart the app.
               -Engine <commit or folder>  a commit, tag or branch, or a local checkout, built as it is.
                                           Without it: the current engine, or the app's pin if that is newer.
               -App <commit>               the desktop app to run. Without it: the current one.
             The app stays open until the engine has passed. If the new pair doesn't start, the old one is put back.
    back     Switch to the engine and app from before the last update. Again: forward.
    stop     Close it.
             update, back and stop refuse while a project is open in it, unless given -Force.
    status   Say what runs.
    unregister  Take Tomada Dev off the "Open with" list of .toma files. update puts it there, for this user only, and
                never makes it what a double-click opens.

  The first update sets it up and needs -Root and -Workspace. It also makes the desktop shortcut. After that, run the
  copy in <Root>\app\desktop\scripts, which finds its own folder.
  Programs in <Root>\tools are used before the installed ones: put bun.exe there if the installed Bun is too old.

  The app runs with `tauri dev` from <Root>\app, but optimised like a release, so it is as fast as one: each start
  builds the interface (a few seconds), and a change made there shows after a restart.

.EXAMPLE
  desktop\scripts\tomada-dev.ps1 update -Root E:\tomada-dev -Workspace E:\films
  E:\tomada-dev\app\desktop\scripts\tomada-dev.ps1 update -Engine 29c93d4dbe82
  E:\tomada-dev\app\desktop\scripts\tomada-dev.ps1 update -Engine <branch>
  E:\tomada-dev\app\desktop\scripts\tomada-dev.ps1 back
#>
[CmdletBinding()]
param(
  # `run` is what the shortcut calls: it stays for as long as the app is open.
  [Parameter(Position = 0)][ValidateSet('start', 'update', 'back', 'stop', 'status', 'unregister', 'run')][string]$Command = 'status',
  [string]$Engine = '',
  [string]$App = '',
  [string]$Root = '',
  [string]$Workspace = '',
  [switch]$SkipSmoke,
  # Let update, back and stop close the app while a project is open in it.
  [switch]$Force,
  # With run: the project to open. "Open with" passes it.
  [string]$Project = '',
  # How many compilers may run at once.
  [int]$Jobs = 6
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3

$Config = 'src-tauri/tauri.devapp.conf.json'
$Repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
function Full([string]$Path) { return [System.IO.Path]::GetFullPath($Path).TrimEnd('\', '/') }
if (-not $Root) {
  $Root = Split-Path -Parent $Repo
  if (-not (Test-Path -LiteralPath (Join-Path $Root 'state.json'))) { throw 'Pass -Root, the folder Tomada Dev is kept in. Only the script in <Root>\app finds it by itself.' }
}
$Root = Full $Root
$AppDir = Join-Path $Root 'app'
$Desktop = Join-Path $AppDir 'desktop'
$StateFile = Join-Path $Root 'state.json'
$RunFile = Join-Path $Root 'run.json'
$Log = Join-Path $Root 'logs\app.log'
$Shortcut = Join-Path $Root 'Tomada Dev.lnk'
$AppTarget = Join-Path $Root 'target\app'

# Run a native command; its output goes to the screen, never into a function's result. Throws on a non-zero exit.
function Native([string]$What, [scriptblock]$Block) {
  $old = $ErrorActionPreference
  $ErrorActionPreference = 'Continue'
  try { & $Block 2>&1 | ForEach-Object { Write-Host "$_" } } finally { $ErrorActionPreference = $old }
  if ($LASTEXITCODE -ne 0) { throw "$What failed (exit code $LASTEXITCODE). The output above has the details." }
}
function Repo-Git([string[]]$GitArgs) {
  $old = $ErrorActionPreference
  $ErrorActionPreference = 'Continue'
  try { return (& git -C $Repo @GitArgs 2>$null) } finally { $ErrorActionPreference = $old }
}
function Read-Json([string]$Path) {
  if (Test-Path -LiteralPath $Path) { return (Get-Content -Raw -LiteralPath $Path | ConvertFrom-Json) }
  return $null
}
function Write-Json([string]$Path, $Value) { $Value | ConvertTo-Json -Depth 5 | Set-Content -Encoding UTF8 -LiteralPath $Path }
function Engine-Exe($Pair) { return Join-Path $Root "engines\$($Pair.engine.folder)\tomada-mcp.exe" }
function Engine-Commit($Pair) { return "$($Pair.engine.commit.Substring(0, 12))$(if ($Pair.engine.changed) { ' + local changes' })" }
function Describe($Pair) { return "engine $($Pair.engine.contract) ($(Engine-Commit $Pair)), app $($Pair.app.Substring(0, 12))" }
# A branch means what was pushed to it, not a local copy that may be behind.
function Find-Commit([string]$Ref) {
  $sha = Repo-Git 'rev-parse', '--verify', '--quiet', "origin/$Ref^{commit}"
  if (-not $sha) { $sha = Repo-Git 'rev-parse', '--verify', '--quiet', "$Ref^{commit}" }
  if (-not $sha) { throw "'$Ref' not found in this clone or on origin." }
  return $sha
}
function Same-File([string]$A, [string]$B) {
  return (Test-Path -LiteralPath $A) -and (Test-Path -LiteralPath $B) -and (Get-FileHash -LiteralPath $A).Hash -eq (Get-FileHash -LiteralPath $B).Hash
}

# Builds, caches and temporary files go in the root, and nothing reads the released app's per-user folder.
function Set-Environment([string]$Target) {
  if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { $env:Path += ";$env:USERPROFILE\.cargo\bin" }
  # Programs only Tomada Dev should use, such as a newer bun.exe than the installed one.
  $tools = Join-Path $Root 'tools'
  if (-not $env:Path.StartsWith("$tools;")) { $env:Path = "$tools;$env:Path" }
  $env:BUN_INSTALL_CACHE_DIR = Join-Path $Root 'cache\bun'
  New-Item -ItemType Directory -Force -Path (Join-Path $Root 'tmp'), (Join-Path $Root 'logs') | Out-Null
  $env:TEMP = $env:TMP = Join-Path $Root 'tmp'
  $env:CARGO_TARGET_DIR = Join-Path $Root "target\$Target"
  $env:CARGO_BUILD_JOBS = "$Jobs"
  $env:TOMADA_HOME = Join-Path $env:APPDATA 'Tomada Dev'
  # The app's native side reads a megabyte of project from the engine at a time: unoptimised, that alone takes a second.
  if ($Target -eq 'app') { $env:CARGO_PROFILE_DEV_OPT_LEVEL = '2' }
}

# --- the running app ----------------------------------------------------------
# By full path: the released app's program has the same name.
function Get-Program([string]$Name) {
  $path = Join-Path $AppTarget "debug\$Name.exe"
  return Get-Process -Name $Name -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $path } | Select-Object -First 1
}
# The `run` process, or null. The start time tells it from another process that got its number later.
function Get-Runner {
  $run = Read-Json $RunFile
  if (-not $run) { return $null }
  return Get-Process -Id $run.pid -ErrorAction SilentlyContinue | Where-Object { "$($_.StartTime.Ticks)" -eq $run.started }
}
# Someone may be working in it: closing it then takes -Force. The app writes what it has open (src-tauri/src/session.rs).
function Assert-NotInUse {
  $app = Get-Program 'tomada-desktop'
  if ($Force -or -not $app) { return }
  $session = Read-Json (Join-Path $env:APPDATA "Tomada Dev\sessions\$($app.Id).json")
  if ($session -and @($session.projects).Count) { throw "Tomada Dev has a project open: $(@($session.projects)[0].path). Nothing was changed. Ask whoever is using it, or pass -Force." }
}
function Stop-App {
  $runner = Get-Runner
  if (-not $runner) { return }
  Write-Host 'Closing Tomada Dev'
  $app = Get-Program 'tomada-desktop'
  if ($app -and $app.CloseMainWindow()) { $null = $runner.WaitForExit(15000) }
  # Only this process and the ones it started.
  if (-not $runner.HasExited) { & taskkill.exe /T /F /PID $runner.Id | Out-Null; $null = $runner.WaitForExit(5000) }
}

# Opens the shortcut through Explorer, so the app gets the user's own environment and not this terminal's, and waits
# until its window and its engine are there.
function Start-App {
  if (-not (Get-Runner)) { Remove-Item -LiteralPath $RunFile -ErrorAction SilentlyContinue }
  & explorer.exe $Shortcut
  Write-Host 'Starting Tomada Dev (the first start after a change to its native side compiles it)'
  $until = (Get-Date).AddMinutes(20)
  while ((Get-Date) -lt $until) {
    Start-Sleep -Milliseconds 500
    $run = Read-Json $RunFile
    if ($run -and ($run.failed -or -not (Get-Runner))) { break }
    $app = Get-Program 'tomada-desktop'
    if ($app -and $app.MainWindowHandle -ne 0 -and (Get-Program 'tomada-mcp')) { return }
    if (-not $run -and (Get-Date) -gt $until.AddMinutes(-19)) { throw "The shortcut didn't start: $Shortcut" }
  }
  $tail = if (Test-Path -LiteralPath $Log) { (Get-Content -LiteralPath $Log -Tail 30) -join "`n" } else { '' }
  throw "Tomada Dev didn't start. The end of ${Log}:`n$tail"
}

# --- switching ----------------------------------------------------------------
function Assert-CleanApp([string]$Commit) {
  if (-not (Test-Path -LiteralPath $AppDir)) { return }
  if ((& git -C $AppDir rev-parse HEAD) -eq $Commit) { return }
  $dirty = & git -C $AppDir status --porcelain --untracked-files=no
  if ($dirty) { throw "$AppDir has uncommitted changes. Commit them there first, or they'd be mixed into another version:`n$($dirty -join "`n")" }
}
# Puts the pair in place and starts it. The app must be closed.
function Enter-Pair($Pair) {
  Set-Environment 'app'
  if (-not (Test-Path -LiteralPath $AppDir)) {
    Native 'git worktree add' { & git -C $Repo worktree add --detach $AppDir $Pair.app }
  } elseif ((& git -C $AppDir rev-parse HEAD) -ne $Pair.app) {
    Native 'git checkout (app)' { & git -C $AppDir checkout --quiet --detach $Pair.app }
  }
  Push-Location $Desktop
  try {
    Native 'bun install' { & bun install --frozen-lockfile }
    New-Item -ItemType Directory -Force -Path 'src-tauri\binaries' | Out-Null
    Native 'agent host build' { & bun scripts/build-agent.mjs }
  } finally { Pop-Location }
  Start-App
}
function New-Shortcut {
  $shell = New-Object -ComObject WScript.Shell
  foreach ($path in $Shortcut, (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Tomada Dev.lnk')) {
    $link = $shell.CreateShortcut($path)
    # A headless console: no terminal window, not even for a moment.
    $link.TargetPath = Join-Path $env:SystemRoot 'System32\conhost.exe'
    $link.Arguments = "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$(Join-Path $Desktop 'scripts\tomada-dev.ps1')`" run"
    $link.WorkingDirectory = $Root
    $link.IconLocation = Join-Path $Desktop 'src-tauri\icons\dev\icon.ico'
    $link.Description = 'Tomada Dev'
    $link.Save()
  }
}
function Same-Pair($A, $B) {
  if (-not $A -or $A.app -ne $B.app) { return $false }
  return $A.engine.folder -eq $B.engine.folder -or ($A.engine.commit -eq $B.engine.commit -and -not $A.engine.changed -and -not $B.engine.changed)
}
# "Open with" for .toma files. Listed, with no file type of its own, so Windows never takes it as the default.
$OpenWith = 'HKCU:\Software\Classes\Applications\TomadaDev.exe'
$OpenWithList = 'HKCU:\Software\Classes\.toma\OpenWithList\TomadaDev.exe'
function Register-OpenWith {
  $values = @{
    $OpenWith = @{ FriendlyAppName = 'Tomada Dev' }
    "$OpenWith\DefaultIcon" = @{ '(default)' = (Join-Path $Desktop 'src-tauri\icons\dev\icon.ico') }
    "$OpenWith\SupportedTypes" = @{ '.toma' = '' }
    "$OpenWith\shell\open\command" = @{ '(default)' = "`"$(Join-Path $env:SystemRoot 'System32\conhost.exe')`" --headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$(Join-Path $Desktop 'scripts\tomada-dev.ps1')`" run -Project `"%1`"" }
    $OpenWithList = @{}
  }
  foreach ($key in $values.Keys) {
    if (-not (Test-Path $key)) { New-Item -Path $key -Force | Out-Null }
    foreach ($name in $values[$key].Keys) { Set-ItemProperty -Path $key -Name $name -Value $values[$key][$name] }
  }
}
function Unregister-OpenWith {
  foreach ($key in $OpenWith, $OpenWithList) { if (Test-Path $key) { Remove-Item -Path $key -Recurse } }
  # The two above it only when nobody else put anything there.
  foreach ($key in 'HKCU:\Software\Classes\.toma\OpenWithList', 'HKCU:\Software\Classes\.toma') {
    if ((Test-Path $key) -and -not (Get-ChildItem $key) -and -not (Get-Item $key).ValueCount) { Remove-Item -Path $key }
  }
}
# From $State's current pair to $Next. If $Next doesn't start, the current pair is put back.
function Switch-To($Next) {
  Assert-CleanApp $Next.app
  Assert-NotInUse
  $was = $State.current
  # The same pair again (a new workspace, a restart) is no update: `back` still goes to the one before it.
  $before = if (Same-Pair $was $Next) { $State.previous } else { $was }
  Stop-App
  Write-Json $StateFile @{ workspace = $State.workspace; current = $Next; previous = $before }
  New-Shortcut
  Register-OpenWith
  try { Enter-Pair $Next } catch {
    $why = $_
    Stop-App
    if ($was) {
      Write-Host 'That pair did not start. Putting the previous one back.' -ForegroundColor Yellow
      Write-Json $StateFile $State
      Enter-Pair $was
    }
    throw $why
  }
  Write-Host "Tomada Dev runs $(Describe $Next)" -ForegroundColor Green
}

# --- commands -----------------------------------------------------------------
$State = Read-Json $StateFile
if (-not $State -and $Command -ne 'update') { throw "Tomada Dev isn't set up in $Root. Run: tomada-dev.ps1 update -Root <folder> -Workspace <folder>" }

switch ($Command) {
  'status' {
    Write-Host "$(if (Get-Program 'tomada-desktop') { 'Open' } elseif (Get-Runner) { 'Starting' } else { 'Closed' }): $(Describe $State.current)"
    if ($State.previous) { Write-Host "Before: $(Describe $State.previous)" }
    Write-Host "Workspace: $($State.workspace)"
  }
  'start' { Start-App }
  'unregister' { Unregister-OpenWith; Write-Host 'Tomada Dev is off the "Open with" list. The next update puts it back.' }
  'stop' { Assert-NotInUse; Stop-App }
  'back' {
    if (-not $State.previous) { throw 'There is nothing to go back to: Tomada Dev was updated only once.' }
    Switch-To $State.previous
  }
  'update' {
    if (-not $State) {
      # It moves this folder from commit to commit, so it must be one it made itself.
      if (Test-Path -LiteralPath $AppDir) { throw "$AppDir is already there, and Tomada Dev didn't make it. Pass another -Root." }
      if (-not $Workspace) { throw 'The first update needs -Workspace, the folder whose projects Tomada Dev opens.' }
      $State = [pscustomobject]@{ workspace = ''; current = $null; previous = $null }
    }
    if ($Workspace) {
      $Workspace = Full $Workspace
      $released = Full (Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'Tomada')
      foreach ($taken in $released, $Root) {
        if ("$Workspace\".StartsWith("$taken\", 'OrdinalIgnoreCase') -or "$taken\".StartsWith("$Workspace\", 'OrdinalIgnoreCase')) { throw "The workspace can't overlap $taken." }
      }
      New-Item -ItemType Directory -Force -Path $Workspace | Out-Null
      $State.workspace = $Workspace
    }

    Native 'git fetch' { & git -C $Repo fetch --quiet origin }
    $appSha = if ($App) { Find-Commit $App } elseif ($State.current) { $State.current.app } else { Repo-Git 'rev-parse', 'HEAD' }
    if (-not (Repo-Git 'ls-tree', '--name-only', $appSha, "desktop/$Config")) { throw "App commit $appSha is from before Tomada Dev." }
    Assert-CleanApp $appSha
    $pin = (Repo-Git 'show', "${appSha}:desktop/engine-pin.json") -join "`n" | ConvertFrom-Json

    if (-not $Engine -and $State.current -and [version]$State.current.engine.contract -ge [version]$pin.contractVersion) {
      $built = $State.current.engine
    } else {
      $folder = Get-Date -Format 'yyyyMMdd-HHmmss'
      $out = Join-Path $Root "engines\$folder"
      $build = @{ EngineOut = $out; EngineDir = (Join-Path $Root 'engine-build'); SkipSmoke = $SkipSmoke }
      if ($Engine -and (Test-Path -LiteralPath (Join-Path $Engine 'Cargo.toml'))) { $build.EngineSource = $Engine }
      else { $build.EngineRef = if ($Engine) { Find-Commit $Engine } else { $pin.engineCommit } }
      Set-Environment 'engine'
      & (Join-Path $PSScriptRoot 'windows-test.ps1') @build
      if ($LASTEXITCODE -ne 0) { throw 'The engine was not updated. Tomada Dev still has the one it had.' }
      $built = Read-Json (Join-Path $out 'engine.json')
      $built | Add-Member folder $folder
      # A newer contract is what Dev is for: the app expects whatever its engine reported here. An older one lacks calls
      # this app makes.
      if ([version]$built.contract -lt [version]$pin.contractVersion) {
        Remove-Item -LiteralPath $out -Recurse
        throw "This engine speaks contract $($built.contract), and app $($appSha.Substring(0, 12)) needs $($pin.contractVersion) or newer. Pass -App with an older app commit, or a newer engine. Nothing was changed."
      }
    }
    Switch-To ([pscustomobject]@{ app = $appSha; engine = $built })

    # Keep the engines of the two pairs.
    $now = Read-Json $StateFile
    $kept = $now.current, $now.previous | Where-Object { $_ } | ForEach-Object { $_.engine.folder }
    Get-ChildItem -LiteralPath (Join-Path $Root 'engines') -Directory | Where-Object { $kept -notcontains $_.Name } | Remove-Item -Recurse
  }
  'run' {
    $mutex = New-Object System.Threading.Mutex($false, 'Local\TomadaDev')
    $first = try { $mutex.WaitOne(0) } catch [System.Threading.AbandonedMutexException] { $true }
    if (-not $first) {
      # Not $app: that is -App here, a text.
      $open = Get-Program 'tomada-desktop'
      # A second start hands its project to the first, brings it to the front and ends.
      if ($open -and $Project) { & $open.Path $Project | Out-Null; exit 0 }
      if ($open) { $null = (New-Object -ComObject WScript.Shell).AppActivate($open.Id) }
      exit 0
    }
    $run = @{ pid = $PID; started = "$((Get-Process -Id $PID).StartTime.Ticks)"; failed = $false }
    Write-Json $RunFile $run
    try {
      Set-Environment 'app'
      $pair = $State.current
      $env:VITE_TOMADA_DEV_WORKSPACE = $State.workspace
      if ($Project) { $env:TOMADA_DEV_OPEN = $Project }
      $env:VITE_TOMADA_DEV_CONTRACT = $pair.engine.contract
      $env:VITE_TOMADA_DEV_ENGINE = Engine-Commit $pair
      # Names what the engine drew. An app commit that leaves the engine's file as it was keeps the prepared previews.
      $env:VITE_TOMADA_DEV_BUILD = (Get-FileHash -LiteralPath (Engine-Exe $pair)).Hash.Substring(0, 16).ToLower()
      Set-Location $Desktop
      # What Help shows is what runs: the linked engine is always the current pair's.
      $linked = Get-ChildItem 'src-tauri\binaries' -Filter 'tomada-mcp-*.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
      if (-not $linked -or -not (Same-File $linked.FullName (Engine-Exe $pair))) { & (Join-Path $PSScriptRoot 'link-engine.ps1') -Engine (Engine-Exe $pair) }
      # A release's React, not the development one, which takes several times as long for each frame.
      & cmd.exe /c "bun run vite build --mode devapp --outDir dist-devapp > `"$Log`" 2>&1"
      if ($LASTEXITCODE -ne 0) { throw "The interface didn't build.`n`n$((Get-Content -LiteralPath $Log -Tail 12) -join "`n")" }
      & cmd.exe /c "bun run tauri dev --config $Config --features dev-app >> `"$Log`" 2>&1"
      if ($LASTEXITCODE -ne 0) { throw "tauri dev stopped with exit code $LASTEXITCODE.`n`n$((Get-Content -LiteralPath $Log -Tail 12) -join "`n")" }
    } catch {
      $run.failed = $true
      Write-Json $RunFile $run
      $null = (New-Object -ComObject WScript.Shell).Popup("$_`n`nThe whole log: $Log", 0, "Tomada Dev didn't start", 16)
      exit 1
    }
  }
}
