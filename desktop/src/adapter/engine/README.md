# Engine client

`EngineClient` implements `TomadaClient` against the local Tomada engine. The
engine runs as `tomada-mcp --root <workspace> --no-app`, a child process that
speaks MCP over stdio. `--no-app` keeps it on its workspace: it never follows the
session records (open projects) that agents' servers read. The engine owns the project, its history and every check. This
client translates between the engine and the UI. It never edits anything
itself, never retries an edit, and never reports success for something the
engine didn't do.

| File | What it does |
| --- | --- |
| `transport.ts` | `LineTransport`: one JSON message per line. The host implements it over its child process. |
| `mcp.ts` | `McpClient`: runs `initialize` and `tools/call` one call at a time, with timeouts, and maps errors to `EngineError`. |
| `errors.ts` | `plainEngineError`: turns an `EngineError` into a plain sentence for the action status, keeping the engine's text as detail. |
| `time.ts` | Converts between exact engine times and UI frames. |
| `mapping.ts` | Maps engine state to UI types, and UI edits to engine ops. Pure functions. |
| `paths.ts` | Handles workspace-relative paths and strips the Windows `\\?\` prefix. |
| `engineClient.ts` | The client itself. |

## Connecting

```ts
const client = new EngineClient(transport, "/abs/workspace", { mediaPresent, mediaUrl });
await client.connect(); // initialize; refuses any contract other than ENGINE_CONTRACT (engine-pin.json)
```

`serverInfo.contract` must equal `ENGINE_CONTRACT` exactly. The crate version
is ignored. `close()` ends the engine by closing its stdin, and the engine
exits with code 0. Run one engine process per workspace.

Errors are `EngineError { code, message, headRevision? }`. When the engine
refuses something, the error carries the engine's code (`stale_revision`,
`invalid_op`, `not_found`, `unsafe_path`, `media`, `unsupported`, and so on)
and its message word for word. The client adds three codes of its own:
`timeout`, `engine_exited` (the message carries the end of the engine's
stderr) and `protocol`.

The UI never shows the engine's message raw. `errors.ts` rephrases known
refusals ("x.mp4 can't be added yet: its sound has 6 channels, and only mono
and stereo sound is supported."), gives a fixed sentence for codes whose text isn't meant for people
(`stale_revision`, `io`, `corrupt`, `timeout`, …), and otherwise shows the
message without the `ops[N]: ` prefix and the "Nothing was committed; branch …
revision N" footer. The original text stays under Details in the action status
and in `console.warn`. Messages this client writes itself are already plain and
pass through unchanged.

## Mapping rules

**Media paths.** `MediaInfo.path` is relative to the workspace for media inside
it. Since 0.15.0 media another server imported from outside its first root is
stored by its whole resolved path, on Windows in the `\\?\` form; the client
uses that path as it is, without the prefix (`mediaPath`).
Such media is outside this app's root only when the path isn't under it
(`outsideWorkspace`); then Media shows it as noPreview and Export refuses it,
by the same test. Media offers **Copy into workspace** (the host copies the
file in) and, for a missing file, **Locate…** (the file chosen, copied in when
outside). Both end in `relinkMedia`: `media_import` of the same bytes relinks
the media by hash, so its clips play from the new place. A file with other
contents can't stand in for it: the engine adds it as new media, which Media
then shows ("b.mp4 was added to Media", or "is already in Media"), and the
original stays as it was.

**Clip level.** Since 0.16.0 an audio clip may carry `gain_db` (set with
`set_clip_gain`, absent at 0). The client reads it into `Clip.levels.gainDb` and
the preview mixer plays it; the app has no control to set it yet.

**Track and master levels.** Since 0.18.0 an audio track may carry `gain_db`
(its fader) and the timeline `master_gain_db`, each absent at 0. The client reads
them into `Track.gainDb` and `Sequence.masterGainDb`; the Mixer's faders send
`set_track gain_db` and `set_master_gain` as undoable edits when let go or on
Enter. The preview applies a track's level per clip (`levelAt`) and the master
level once on the mix's master node, as the engine does.

**Solo.** Solo is the app's, for listening (held per session, never sent). From
0.17.0 the engine refuses `set_track solo:true` and hears every unmuted track; a
project an older engine saved may still hold a solo. The app shows it as stale
on the solo button ("Stored solo, not applied") and leaves it out of the preview,
which matches the export. Turning it off, or removing its track, sends
`set_track solo:false`, which clears it.

**Projects.** A project's id is its `.toma` path relative to the workspace
root. New projects are 1920×1080 at 30 fps (`NEW_PROJECT`). A project must sit
inside the root, and the engine creates no folders. If a project has no
timeline (it was created without a frame rate), the client refuses to open it.

**Time.** The engine stores exact rational seconds such as `"3/2"`. The UI
uses integer frames at the sequence rate.
- Frames to seconds is `frames / frame_rate`, which is exact.
- Seconds to frames uses the engine's own grid rule: a time lands on frame
  `ceil(t × fps)`, the first frame at or after it. A clip's duration is
  `ceil(end × fps) − ceil(start × fps)`, so the UI shows a clip exactly where
  the engine renders it. Every time the UI sends lies on the grid, so the round
  trip is exact. Only times another client placed off the grid get rounded.
- Source length is measured from source time 0 to the end of the shorter
  stream (picture or sound) and rounded **down**. The UI then never offers
  source material the engine would refuse.

**Tracks.** Engine video track `k` becomes `V{k+1}` and audio track `k`
becomes `A{k+1}`. A track's id and its ref are the same. The tracks shown are
V1 up to the highest video track in use, then A1 up to the highest audio track
in use or configured, ordered Vn…V1 then A1…An. Audio mute, role and level come
from the engine; a stored solo is only marked stale.

**Links.** The engine keeps links since contract 0.50.0 (docs/linked-clips.md):
clips with the same `link` belong together, shown as `linked-<link>`, and a
clip whose `link` no other has was separated. Older projects, and what an older
agent made, say nothing of it. Among clips without a `link`, two rules find the
pairs, shown as link `link-X` for picture clip `X`:
1. A video clip with id `X` and an audio clip with id `X-sound` form one
   linked pair, even when moved apart. When the UI inserts linked picture
   and sound, the sound is stored as `X-sound`.
2. Any other video clip and audio clip of the same media at the same place
   (same start, source in and duration) form a pair, one to one. This links
   clips another client made, such as an agent's `vA` and `aA`. An `X-sound`
   whose `X` is gone is never paired this way: it was another clip's sound.

The first move, trim or split of such a pair puts it down as one with
`link_clips`. The app names every clip an edit is for: one whose partner isn't
named says `alone`.

**Edits.** Each UI edit becomes one `edit_apply` call. The call carries
`expected_revision` (the head this client last read) and a fresh `batch_id`.
The engine commits all of it or none of it, and one undo reverses it.

| UI edit | Engine ops |
| --- | --- |
| `insert` | `add_clip`. A linked pair arrives as a `batch`, which is still one edit. |
| `move` | `move_clip` with `delta_frames` for each clip. Clips are ordered so that none lands on a clip that hasn't moved yet. `track` is set when a single clip changes track. |
| `trim` | `trim_clip` with `edge` and `delta_frames`. |
| `delete` | `remove_clip`. |
| `speed` | `set_speed` with the exact fraction at which the clip lasts so many frames; `push` when later clips move along. Its sound follows the pitch: the engine keeps none yet. |
| `hold` | `set_speed` 0 with `sound: "pause"`, so picture and sound behind the frame wait. |
| `split` | `trim_clip` to the cut, plus `add_clip` for the right part, using exact times. A split pair stays a pair (`Y`, `Y-sound`). |
| `track` | `set_track` for audio mute, role and level (`gain_db`), and `solo:false` only to clear a stored solo. Hidden, locked, colour and a new solo are held by the client. |
| `master` | `set_master_gain`. |
| `removeTrack` | `remove_clip` for each clip on the track, after `set_track solo:false` if the track holds a stored solo. Only the top picture track or the bottom sound track: engine tracks exist while clips are on them and are never renumbered, so a track between others is refused ("The engine can't remove a track between others yet"), as is a sound track whose mute, level or role isn't the default. A linked partner on another track keeps its clip, by itself from then on. |
| `batch` | All of the ops above, flattened into one `edit_apply`. |

The engine refuses edits rather than clamping them. For example, it refuses
overlaps, trims past the source or before 0, and cuts into a level change.
The client passes the engine's message through.

**Stale head.** If someone else edited the project first, the engine answers
`stale_revision` with the new head. The client throws that error, and the
store reloads the project and tells the user. The client never retries an
edit on its own.

**Undo and redo.** `edit_undo` undoes the newest edit that hasn't been undone
yet, whoever made it, and records the undo as a new revision; `edit_redo` makes
again the edit the newest undo took back. `canUndo`, `canRedo` and the undo
label come from the main branch in `project_status` (`branches`), read in the
same call that produced the timeline on screen, so the flags and the head never
run ahead of what the user sees. `historyState` returns them without a new read.
Each app edit gives `edit_apply` an imperative `label` ("Delete beach.mov"),
so the top bar reads "Undo Delete beach.mov"; the status keeps the past
tense ("Deleted beach.mov") and its toast-only notes.

**Media.** `importPaths` takes absolute paths inside the workspace root, by
convention under `media/`. The host copies files in. The client refuses paths
outside the root and lets the engine check the rest. Importing the same bytes
twice yields the same asset. An asset's id is the media hash. The engine
doesn't report whether a linked file is still on disk, so the host can pass
`mediaPresent` to check, and missing files then show as `missing`. Without it,
the client doesn't check. The host also passes `mediaUrl` to turn a file into
something the webview can play.

## Held by the client for the session only

The engine has no track colour, and before contract 0.41 no hide or lock (docs/hide-and-lock.md). With an older
engine the client keeps a track's hide and lock in memory with its colour: they apply in the UI, are never sent to the
engine, **are lost when the app restarts** and record no undo step; a text or graphics layer's `layerState` is refused
with a reason. The recent-projects list is also kept in memory, because
the engine has no project list; a host-side listing will replace it.

## Export

`exportProject` makes an Editable project copy with `project_export` (0.37.0) in
`exports/<folder>`, in an engine of its own like a video export: progress,
Cancel and edits meanwhile work the same way. The app makes `exports/` first.
Originals a refused copy needs (`not_found`) are read from the message's
`(sha256 …)` and listed on the error as `originals`.

`exportVideo` renders the whole timeline with `render_range` at the revision
shown when Export was pressed, to a free name in `exports/`. The engine
renders to `.<name>.<pid>-<n>.tmp` beside it and renames at the end, so the
published path never holds part of a render.

The engine answers one call at a time, so the desktop app renders in a second
engine of its own (`exportEngine`: the same binary, root and `--no-app`) and
the first keeps answering edits. Cancel stops that engine and deletes its
`.tmp` files (`removeExportScraps`). A missing original is refused before
anything starts, by name.

Since contract 0.20 the render reports progress: the call carries
`_meta.progressToken`, and `notifications/progress` messages (stage and
percent) reach `exportVideo`'s `onProgress`. Cancel first sends
`notifications/cancelled`, so the engine stops and removes its own `.tmp`.
If it hasn't answered within `cancelGraceMs` (2 s), the export engine is
closed as before.

## Not supported, and why

| Capability | Reason |
| --- | --- |
| `value` | 0.31.0: while the property has keys, `set_keyframe` at that frame (clamped into the clip); otherwise its static value, `set_transform` with that field alone (position sends x and y) or `update_effect` for a blur radius. A clip the value doesn't change sends nothing. Scale and opacity are % in the app, 0–1 in the engine. |
| `keyframe`, `moveKeyframe`, `clearKeyframes` | 0.31.0: `set_keyframe` / `remove_keyframe`, `move_keyframe`, `clear_keyframes`, one to one; `at` is seconds on the clip. Sound and text keys (volume, size) are refused: the engine has none. Lanes are read back into `clip.keyframes`. |
| `addEffect`, `updateEffect`, `removeEffect`, `addTransition`, `updateTransition`, `removeTransition` | 0.29.0+: one to one (`effectOp`, `transitionOp`); transition sides in exact seconds. |
| `reset` | Transform only, as one edit: `set_transform` back to the defaults for the fields that differ, and `clear_keyframes` for each keyed transform lane. Sound and text are refused. |
| `setCaptions`, `cueText`, `cueTime`, `removeCue`, `captionStyle`, `captionTrack` | 0.35.0 (docs/captions.md): `set_captions` (or `null` to remove), `update_cue` with only the text or the edge that changed, `remove_cue`, `set_caption_style` (with `cue` for one caption, `reset: true` for Reset), `set_caption_track` for the eye and the lock. Cue frames go as exact seconds and come back rounded up, as the engine's `first_frame`/`end_frame`. The bundled DM Sans is the engine's default font and is sent as no font; going back to it clears the font (`font: null`, 0.36.1); any other is refused until fonts can be imported, unless it is a media hash already in the project. A locked track's refusals come from the engine as `invalid_op`. |
| `props` | Not wired: Properties edits a value with `value`; the engine has no per-clip sound or text settings. Clip level (`gain_db`, 0.16.0) is covered above. |
| `frame` | The engine fixes the frame size when the project is created, and its backdrop is an image. |
| `track` mute/solo/role on picture tracks | The engine has these for audio tracks only. |
| Moving several clips to another track at once | The UI never asks for it, and it has no clean mapping. |
| Text clips | Engine text layers aren't wired to the timeline UI. |
| `importFiles`, `createFromFiles` | Browser `File` objects can't reach the engine. Use file paths instead. |
| Agent | The in-app agent isn't connected. Agents edit over MCP, and the app shows their changes after a reload. |

## Tests

Unit tests use an in-memory transport (`__tests__/fakeTransport.ts`). The
integration tests run the real engine, and are skipped unless `TOMADA_MCP`
points at the binary. They also need `ffmpeg` on `PATH`.

```sh
TOMADA_MCP=/path/to/target/debug/tomada-mcp bunx vitest run src/adapter/engine
```
