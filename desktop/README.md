# Tomada desktop

The desktop client for Tomada. It's a thin client: the engine owns projects, edits, rendering and agent sessions, and the UI only draws state and sends requests. Inside the desktop app it starts the pinned local engine (`tomada-mcp`, see `engine-pin.json`) and works on real projects. In a plain browser it runs on its own against deterministic local fixtures (demo mode, nothing saved).

## Architecture

| Path | Role |
| --- | --- |
| `src/adapter/client.ts` | `TomadaClient`, the single boundary between the UI and Tomada. UI code depends only on this interface. |
| `src/adapter/fixtureClient.ts` | In-memory demo client used in the browser and in tests. It plays real local files, never writes to disk, contacts no model, and labels itself **Demo mode**. |
| `src/domain/` | UI-side types (time in integer frames at the sequence rate), formatters, drag payloads, and the pure edit ops the fixture client applies. |
| `src/state/store.ts` | Shared Zustand store for linked selection, playback, timeline view, panels and chats. |
| `src/styles/tokens.css` | Semantic design tokens with light and dark modes. Components use meanings like `--color-accent`, never raw colors. |
| `src/features/*` | Home, media, viewer, timeline, agent and properties panels, each with its own tests. |
| `src-tauri/` | Native Tauri 2 host, isolated from the engine's Cargo workspace. |

Wiring the SDK means adding a second `TomadaClient` implementation and returning it from `createClient()` in `src/adapter/index.ts`.

What demo mode doesn't do: it doesn't save to disk, doesn't send agent requests (messages are marked **Not sent** with the reason), and doesn't export (Export is disabled).

## Checks

```sh
bun run typecheck   # strict TypeScript
bun run test        # Vitest + Testing Library
bun run build       # production bundle in dist/
node scripts/screenshots.mjs   # with `bun run dev` running: 1440×900 light/dark captures in screenshots/
```

### Timeline visual checks

`conformance.html` (dev server only, not in the build) renders the timeline alone at 1096 × 363 with a project shaped like design 10D.

```sh
BASELINE_DIR=scripts/visual-baseline/timeline node scripts/timeline-conformance.mjs out/
```

This captures it in dark and light at @1x and @2x, compares each with the committed baseline, and exits 1 when more than 0.02% of pixels differ. The baselines were captured with Chrome on Windows; font rasterising differs on other systems, so recapture there rather than compare. After an intended visual change, run the script with `scripts/visual-baseline/timeline` as the output folder and commit the new PNGs.

Set `REDLINE_DIR` to a local copy of the timeline redline (not in the repo) to also get per-region diffs against 10D and a `compare.html` with side by side, overlay and diff views. Set `URL` when the dev server isn't on port 5173.

## Native host

The UI is a Vite + React app in `src/`. The native shell is a standalone Tauri 2 project in `src-tauri/`. It is not part of the root `app/Cargo.toml` workspace. It bundles the engine as a sidecar; the UI starts it for the workspace and talks MCP over stdio (`src/adapter/host/tauriTransport.ts`, `src/adapter/desktop.ts`).

Run these from `desktop/`:

| Command | What it does |
| --- | --- |
| `bun install` | Install JS deps from the committed `bun.lock`. |
| `bun run fixtures:media` | Generate the demo media into `public/demo/` with ffmpeg: street, interview, product, beach and harbor `.mp4` files with `.jpg` thumbnails, `music.m4a` and `manifest.json`. Everything is synthetic and about 5.5 MB in total. Existing files are kept; use `FORCE=1 bun run fixtures:media` to rebuild them. Needs `ffmpeg`, `ffprobe` and `python3`. |
| `bun run dev` | Run the UI in a browser at http://127.0.0.1:5173 (demo mode, no native host). |
| `bun run tauri dev` | Open the UI in a native Tauri window (1440×900, min 1100×700). Tauri starts `bun run dev` itself. |
| `bun run tauri build` | Build a release bundle from `dist/`. |

On Windows the window has no system title bar: `src-tauri/tauri.windows.conf.json` turns decorations off, and the Home and Editor headers draw their own minimize, maximize/restore and close buttons (`src/components/WindowControls.tsx`) with `data-tauri-drag-region` on their empty space. Tauri merges that file as a JSON Merge Patch, which replaces arrays whole, so its window entry repeats the base one; a test keeps the two in sync. macOS and Linux keep their system title bar, and the browser build shows no window buttons.

`tauri dev` and `tauri build` need the [Tauri prerequisites](https://tauri.app/start/prerequisites/): Rust **1.92 or newer** (`tauri` 2.13 requires it), a C toolchain, and on Linux `pkg-config` plus the WebKitGTK 4.1, GTK 3, libsoup 3 and librsvg dev packages. On macOS you need the Xcode command-line tools. On Windows you need MSVC build tools and WebView2.

### Drag and drop

`dragDropEnabled` is on, so Tauri hands OS file drops to the app with real paths (`src/adapter/host/fileDrop.ts`, positions converted from physical pixels with `devicePixelRatio`). Files dropped on Media are imported; files dropped on the timeline are imported and then placed at the drop point as one undoable edit, with a pending marker while they import (`DesktopEngineClient.importDroppedPaths`, `store.dropFilesOnTimeline`).

On Home, Home listens for the same OS drops itself, because the editor's listener isn't mounted there. Footage starts a project named after the first file in the default folder (`beach 2` if `beach.toma` exists; a project file is never replaced), imports it, and places a single file on the timeline or cues the first video of several as Source (`store.createFromPaths`). A dropped `.toma` opens the matching Recent project.

On Windows, wry then replaces WebView2's OLE drop target, and HTML5 drag and drop inside the page stops working. So every drag inside the app (Media to the timeline or the Agent, and clip, track and range references) is a pointer drag (`src/app/dnd/itemDrag.ts`): it starts after 4 px of movement and plans the drop from the release point. Edits, undo, redo and placements run one at a time in the order asked, so a second drop released before the first one's edit returns never meets a stale revision.

Edits an agent makes to the open project over its own MCP connection appear in the app on their own (`src/app/externalChanges.ts`). The app watches the open project (`project_watch`, contract 0.17.0): the engine sends a notice when another client commits or links media, and the app catches up at once by applying `timeline_diff` from the revision it shows to the newest notice. Its own commits come back marked `own` and are skipped. A reset, or a change to the canvas, background, layers, frame rate or master level, reads the whole project again with `project_status`. If the watch can't start or the engine ends it, the app falls back to checking the head about once a second while the window is visible. Either way it also checks when the window regains focus. A change reloads the timeline and history through the same path as a stale-revision recovery: selection and playhead stay, and "Updated from agent" shows briefly. A change that arrives while something is being dragged, or while a sync is running, waits and is applied right after. Syncs run in the edit queue so the app's own edits are never mistaken for someone else's.

### The engine's picture in the viewer

The viewer plays footage itself and can't draw everything the engine can: text and vector layers, or whatever a newer engine adds. There it shows the engine's own picture (`src/features/viewer/useEnginePicture.ts`), drawn in an engine process of its own so edits never wait for it.

- **Paused**, it shows the engine's frame for the playhead (`render_png`), the same pixels as the export.
- **Playing**, 2-second stretches that need it are drawn ahead as videos (`render_range`), from the playhead on, and play like clips on a track above the others. Other stretches play as before. The sound always comes from the project's own clips.
- **What needs the engine** is decided from the project's state as the engine reports it (`picturePlan.ts`): that file lists what the viewer can draw, and anything else goes to the engine, along with files this computer can't decode. Add to the list only what the viewer draws exactly as the engine does.
- **After an edit**, only the stretches where the edited thing shows are drawn again. "Preparing preview…" shows where one isn't ready.

A track hidden with its eye button is hidden only in the app, which the engine doesn't know, so the viewer draws by itself while a picture track is hidden. The pictures are in `.tomada-preview\` in the workspace, kept for a week for the engine build that drew them, so a film opened again plays at once; you can delete the folder while the app is closed.

### Projects anywhere

A project opens where it is: chosen in Open project, dropped on Home, or opened from Windows. `src-tauri/src/projects.rs` remembers what was chosen and checks it again at every open; choosing happens on the native side, so the webview can't give itself access. Opening one gives the app the folder the project is in and **everything below it**, to read, add to and write to, until the app closes: for a project lying in Downloads, that is all of Downloads. Keep a project and its media in a folder of their own. The web view can't delete there: `src-tauri/src/scraps.rs` deletes only the app's own preview pictures and what a stopped render left. A drive's root, the home folder and system folders are refused.

A project can also list media outside its folder, and it can come from anyone, so nothing looks at such a file before the person allows it: a look at `\\server\share\x.mp4` contacts that server. **Allow these files?** asks once, names network paths, and the answer is kept for exactly those paths in `projects.json`. `src-tauri/src/outside.rs` takes the list from the engine's own replies, so the web view can't name a file the project doesn't list. The web view takes for inside only a plain relative path that stays in the folder or a plain path under it; every other spelling is asked about, and one that is no file on a disk or a share can't be allowed. Until they are allowed, the engine isn't asked to draw or play a timeline that uses them, because it looks for a file's folder before it refuses one outside its root. Files a person imports or locates are copied into the project's folder and need no question.

`src/adapter/projects.ts` routes the calls: projects in the workspace keep the workspace's engine, and each other folder gets an engine of its own, rooted there. A project in a folder *inside* the workspace can be either, and its media is found from the folder its engine was started in, so it always gets the kind it was made with: noted in `projects.json`, or for an older project told by where its media is. Imported media, exports and caches go in the project's folder. Media linked from outside that folder previews once it is allowed, but can't be exported yet.

### Known VPS limitation

The VPS can run `bun run dev` and `fixtures:media`, but not the native host. It has no system Rust, no `cc`, no `pkg-config` and no WebKitGTK, and we don't install system packages there. Even with a borrowed toolchain and linker, `cargo check` stops at `glib-sys` because `pkg-config` is missing. Build and run the native window on a dev machine (the Windows laptop or a Mac).

Icons in `src-tauri/icons/` are generated placeholders (cobalt `#324DE4` square with a diagonal cut). To regenerate them from a new 1024×1024 PNG, run `bunx tauri icon path/to/icon.png -o src-tauri/icons`.

## Desktop with the engine (Windows)

The desktop app starts the local `tomada-mcp` engine as a Tauri sidecar and talks MCP to it over stdio, one engine process per workspace. There is no network listener. The desktop and the engine are built from the same repo, but they're tested as a pinned pair: `desktop/engine-pin.json` names the engine commit and the exact contract version this desktop build accepts. The app refuses an engine that reports any other contract. To move to a newer engine, change `engineCommit` (and `contractVersion` if the contract changed) in that file.

### Prerequisites

| Tool | Version | Notes |
| --- | --- | --- |
| Git | any recent | |
| Rust via [rustup](https://rustup.rs) | rustup installs the pinned toolchains | The engine builds with the repo root's `rust-toolchain.toml` (1.91.1). The desktop host builds with `desktop/src-tauri/rust-toolchain.toml` (1.100.1), because Tauri 2.13 and its plugins need 1.94 or newer. |
| Visual Studio Build Tools | 2022 or newer, "Desktop development with C++" | The MSVC compiler and linker. The engine's bundled SQLite and the Tauri host both need it. |
| WebView2 runtime | any | Already installed on Windows 11. |
| FFmpeg | 6.1 and 9.0.2 tested | `ffmpeg` and `ffprobe` on `PATH`, or `TOMADA_FFMPEG` and `TOMADA_FFPROBE` set to their full paths. Needs libx264, FFV1 and AAC. The Windows installer bundles 9.0.2 (gyan.dev "essentials", GPL), and its CI job runs the engine smoke test on that copy (`.github/workflows/installer.yml`). |
| Bun | **1.5.0 or newer** | Older Bun can't read `bun.lock`. `package.json` names `bun@1.5.0`. |
| Python 3 (`py`) | 3.10 or newer | Only for the engine smoke test. |
| GPU | DX12 or Vulkan adapter | A software adapter works but is slow. |

The app passes its environment to the engine unchanged, so `PATH`, `TOMADA_FFMPEG`, `TOMADA_FFPROBE` and `TOMADA_ADAPTER` set before launch reach it.

### One command

Run this from the repo root, in your existing clone. It doesn't clone anything.

```powershell
powershell -ExecutionPolicy Bypass -File desktop\scripts\windows-test.ps1
```

It checks the tools, builds the engine at the pinned commit, runs the engine smoke test, checks the engine's contract version, links the engine, runs `bun install --frozen-lockfile` and starts `bun run tauri dev`. Before launching it prints the desktop and engine commits, the contract version, both `rustc` versions, the Bun version, the FFmpeg it found and the workspace.

| Option | What it does |
| --- | --- |
| `-DesktopRef <sha, tag or origin/branch>` | Check out that desktop commit first (detached). Stops if tracked files have uncommitted changes. Without it the current checkout is used. |
| `-EngineRef <sha or tag>` | Build this engine commit instead of the one in `engine-pin.json`. |
| `-SkipSmoke` | Skip `scripts\engine_smoke.py`. If the engine commit doesn't have that script, the step is skipped with a note. If the smoke test fails, the script stops and prints the path of the saved output. Send that file to core. |
| `-Build` | Run `bun run tauri build` instead of `tauri dev`. |
| `-NoLaunch` | Do everything except start the app. |
| `-Workspace <folder>` | Tester workspace. Only the default, `Documents\Tomada`, is supported for now; the script stops on any other folder. |
| `-EngineSource <folder>` | Build that checkout of the engine as it is, uncommitted changes included. |
| `-EngineOut <folder>` | Only build and test the engine and put it in that folder. |
| `-EngineDir <folder>` | Where the engine is built. Default: `%LOCALAPPDATA%\Tomada\engine-build`. |

The desktop and the engine are different commits of one repo, so the engine is built in a detached `git worktree` of your clone at `-EngineDir`. It is not a second clone, and it keeps its own cargo cache so later builds are incremental.

### Tomada Dev

A second app for trying engine and interface changes beside the released Tomada. It has its own name, icon, app identifier, web profile, session records (`%APPDATA%\\Tomada Dev`) and workspace, so both can be open at once and neither sees the other's projects. An orange **Dev** mark sits by its window buttons, and **Help** shows the engine's contract version and commit. Set it up once, from any checkout:

```powershell
powershell -ExecutionPolicy Bypass -File desktop\scripts\tomada-dev.ps1 update -Root E:\tomada-dev -Workspace E:\films
```

`-Root` gets everything it builds. `-Workspace` is the folder whose projects it opens, at any depth. That also puts **Tomada Dev** on the desktop, which starts it without a terminal. Afterwards, run the script in `<Root>\app\desktop\scripts`:

| Command | What it does |
| --- | --- |
| `update -Engine <commit, branch or folder>` | Build that engine (a branch as it was last pushed), or a local checkout as it is, run its smoke test, link it and restart the app. The app stays open until the engine has passed, then closes, which stops an export in progress. |
| `update -App <commit>` | Run another commit of the desktop app. Can go with `-Engine`. |
| `back` | Return to the engine and app from before the last update. Run it again to go forward. |
| `start`, `stop`, `status` | Open it, close it, or say what it runs. |

`update` also adds it to the "Open with" list of `.toma` files, for this user only and never as what a double-click opens; `unregister` takes it off.

`update`, `back` and `stop` refuse while a project is open in it, unless given `-Force`.

It runs `tauri dev` in `<Root>\app`, a worktree of this clone, built as fast as a release: a change saved there shows after a restart. For one that shows at once, use `bun run tauri dev` in a checkout. Commit there before updating to another app commit. Tomada Dev expects the contract its engine reported when it was built, so an engine newer than `engine-pin.json` works without a change here; an older one is refused. The released app takes only the pinned contract. An agent's own `tomada-mcp` finds the released app unless `TOMADA_HOME` is set to `%APPDATA%\Tomada Dev`.

None of this is in a release: the native side is behind the `dev-app` Cargo feature, which refuses to compile without debug assertions, and the web side is dropped from every `vite build`.

### The same steps by hand

From the repo root, with the engine commit from `desktop\engine-pin.json`:

1. Build the engine at the pinned commit:

   ```powershell
   git fetch origin
   git worktree add --detach "$env:LOCALAPPDATA\Tomada\engine-build" <engineCommit>
   cd "$env:LOCALAPPDATA\Tomada\engine-build"
   cargo build --release --bin tomada-mcp
   ```

   Later runs: `git -C "$env:LOCALAPPDATA\Tomada\engine-build" checkout --detach <engineCommit>`, then build again.
2. Run the engine smoke test. It needs only Python's standard library and does 25 checks. The root must not exist yet, so use a new folder name each run (or delete the old one), and add `--keep` to keep its files after a clean run. If it fails, save the full output for core:

   ```powershell
   py scripts\engine_smoke.py --server target\release\tomada-mcp.exe --root out\smoke 2>&1 | Tee-Object smoke.log
   ```

   The script does this for you, with a fresh `out\smoke-<time>` root each run and the output in `out\smoke-<time>.log` next to it. The engine's own guide to launching and driving it is `docs/engine-process.md` in the repo.

3. Link the engine as the sidecar, install and run the app from `desktop\` in your clone:

   ```powershell
   cd <your clone>\desktop
   scripts\link-engine.ps1 -Engine "$env:LOCALAPPDATA\Tomada\engine-build\target\release\tomada-mcp.exe"
   bun install --frozen-lockfile
   bun run tauri dev
   ```

   `link-engine.ps1` copies the engine to `src-tauri\binaries\tomada-mcp-<target triple>.exe`, the name Tauri's sidecar config expects. That copy is gitignored. Without `-Engine` it takes `..\target\release\tomada-mcp.exe`, which is the engine built in your clone's root. On macOS and Linux, use `scripts/link-engine.sh [path]` instead.

### The test workspace

- The workspace is the folder where projects (`*.toma`) and copies of imported media (`media\`) live. It defaults to `Documents\Tomada`. Only this default workspace is supported for now: the app's file and media access is granted to that folder alone, so `windows-test.ps1` stops on any other `-Workspace`, and the app ignores any other folder and opens the default. There's no folder picker in the app yet. Projects saved in the workspace are listed on Home after a restart.
- **Keep it outside every checkout and build folder.** Updating the desktop or the engine, switching commits or rebuilding never touches it. The script creates it if it's missing and refuses a workspace inside the repo or the engine build folder. No script deletes, cleans or moves anything in it.
- Media you import from outside the workspace is copied into `media\`. Existing files are never overwritten. A file with the same name and identical bytes is reused. A different file gets a new name such as `clip-1.mp4`.
- The engine keeps a render cache in `.tomada-cache\` inside the workspace, up to 2 GiB. You can delete it while the app is closed; the engine rebuilds it.

### Troubleshooting

When something fails, report the exact error text, the commit and version lines the script printed, and the last lines of the terminal.

| Symptom | Cause and fix |
| --- | --- |
| Build stops with `Tomada engine not found: src-tauri/binaries/tomada-mcp-...` | The sidecar isn't linked. Build the engine, then run `scripts\link-engine.ps1`. |
| The app says it couldn't start the Tomada engine | The linked binary is missing or blocked by antivirus. Link it again and restart the app. |
| `ffmpeg not found` from the script, or engine errors mentioning ffmpeg/ffprobe | Put both on `PATH`, or set `TOMADA_FFMPEG` and `TOMADA_FFPROBE` to full `.exe` paths, then open a new terminal. |
| `Contract mismatch` from the script, or the app refuses the engine version | The engine isn't the pinned commit. Build the commit in `engine-pin.json`, or re-run the script without `-EngineRef`. |
| `Bun ... is too old` or a lockfile parse error | Run `bun upgrade` (1.5.0 or newer). |
| `requires rustc 1.9x or newer, while the currently active rustc version is 1.91.1` | Run the desktop build from `desktop\` so rustup picks `src-tauri\rust-toolchain.toml`. Running `rustup toolchain install 1.100.1` there fixes a missing toolchain. |
| Errors about `\\?\C:\...` paths from ffmpeg | A known Windows risk: the engine returns verbatim paths and one reached ffmpeg unchanged. Report the full message. |
| Rendering fails or picks the wrong GPU | Set `TOMADA_ADAPTER` to part of the adapter's name (for example `NVIDIA`, `AMD`, `Intel` or `Microsoft Basic Render`) before launching. Report which DX12 or Vulkan adapter it used. |
| A console window flashes when rendering | Shouldn't happen at the pinned engine: it starts ffmpeg and ffprobe with no window, and the app starts the engine with no window. If you see one, report it with the engine commit. |
| Engine smoke test fails | Send the whole `out\smoke-<time>.log` the script names, plus the commit lines it printed. The failed run's folder is kept next to it. |
