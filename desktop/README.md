# Tomada desktop

The desktop client for Tomada. It's a thin client: the engine owns projects, edits, rendering and agent sessions, and the UI only draws state and sends requests. The client doesn't depend on the engine yet. It runs on its own in a browser against deterministic local fixtures, so the UI can move ahead while the SDK is being built.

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

## Native host

The UI is a Vite + React app in `src/`. The native shell is a standalone Tauri 2 project in `src-tauri/`. It is not part of the root `app/Cargo.toml` workspace and has no engine dependency yet. The engine/SDK bridge (the local app server behind the typed client boundary) will attach in `src-tauri/src/lib.rs`.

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

### Known VPS limitation

The VPS can run `bun run dev` and `fixtures:media`, but not the native host. It has no system Rust, no `cc`, no `pkg-config` and no WebKitGTK, and we don't install system packages there. Even with a borrowed toolchain and linker, `cargo check` stops at `glib-sys` because `pkg-config` is missing. Build and run the native window on a dev machine (the Windows laptop or a Mac).

Icons in `src-tauri/icons/` are generated placeholders (cobalt `#324DE4` square with a diagonal cut). To regenerate them from a new 1024×1024 PNG, run `bunx tauri icon path/to/icon.png -o src-tauri/icons`.
