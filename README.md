# Tomada

A headless editing engine that agents drive directly. **M0, "hello frame"**, placed a title on a still. **M1, "first cut"**, added moving pictures and sound: a timeline of clips at exact times, versions you can branch, previews of a time range, and a cuts-only export for another editor. **M2a, "editable type"**, added shaped multilingual text with named ranges and SVG layers whose paths can be edited one at a time. **M2b, "motion"**, lets those layers move: depth, squash, tracking, a camera and strokes drawn by length, rendered into complete sequences in which any frame can be reached directly. **M2c, "incremental rendering"**, reuses frames across revisions, ranges and restarts, so an edit redraws only the frames it changed, and adds a blur. Since then, **sound** has gained the first edit that is not a cut: the level of part of a clip, such as one word, with a mix cut at exact samples and loudness measured for the whole programme. No UI, transitions or plugins yet.

What works today:

- a `.toma` project: one SQLite file holding embedded assets, links to media and every committed edit
- a timeline of video and audio clips timed with exact fractions, so 24000/1001 fps footage, a 30 fps timeline and 48 kHz sound never drift
- decoding and encoding through FFmpeg, with the engine choosing every source frame and sample itself
- versions: branch from any saved revision and edit it without touching the others
- range renders with sound, lossless for checking or H.264 for viewing, and a frame-by-frame, sample-by-sample comparison of two revisions
- a cuts-only OpenTimelineIO export with a report of what survived, what was approximated and what was dropped
- text shaped with the font's own rules, in any direction: joining scripts, ligatures, kerning, combining accents and font fallback, with named character ranges that survive edits to the wording
- SVG layers: filled and stroked paths, each selectable by id and editable on its own
- motion on text and vector layers, authored as channels of eased tracks and evaluated from the frame's time alone, so a seek, a replay and a restart give the same frame
- incremental rendering: composited frames are cached by what they show and reused across revisions, branches, undo, ranges, seeks and restarts, within a size limit; any render can be drawn clean, and the engine can check one against the other
- a Gaussian blur of a text or vector layer, as a motion channel
- sound levels: the level of any part of an audio clip, stepped or ramped, stored on the clip and resolved to exact samples; fades in and out of a clip; a role, mute and level for each audio track, and a master level stored in the project; a track that ducks under the clips of other tracks, such as music under a voice; a mix of any range or any tracks as a float WAV; integrated loudness and true peak of the programme, and one level that brings it to a target ([docs/audio.md](docs/audio.md))
- a Rust/wgpu renderer for stills, text, vector paths and scaling, and inspection that measures where ink actually landed
- an MCP server on stdio (`tomada-mcp`) and a typed Rust SDK (`tomada::Workspace`) over the same operations
- grouped edits that commit completely or not at all, stale-write checks, retry keys, undo and redo
- replay: the state at any revision is rebuilt from stored operations and checked against its hash, with checked snapshots so a long history opens quickly

## Build and test

Needs Rust 1.91.1 (picked up from `rust-toolchain.toml`), a C compiler for the bundled SQLite, and a Vulkan, DX12 or Metal adapter. A software adapter such as Mesa llvmpipe is enough. Video and audio need the `ffmpeg` and `ffprobe` programs on `PATH`, or named by `TOMADA_FFMPEG` and `TOMADA_FFPROBE`, built with libx264, FFV1 and AAC. Tested with FFmpeg 6.1.

```
cargo test
```

The tests start the real `tomada-mcp` binary and talk MCP to it.

`tests/e2e.rs` covers stills: initialize, tool listing and calls; placing, editing and undoing a title; ink bounds checked against the PNG on disk; a failed batch leaving nothing behind; stale revisions; output path safety; a server restart; and replay through the SDK with identical state and pixels on the same adapter.

`tests/first_cut.rs` covers the first cut. It generates synthetic media, lays a founder's dialogue under a muted screen insert, branches, and moves the insert six frames earlier. The test works out the expected result on its own: it picks each source frame with its own arithmetic and decodes the sources and the rendered files with FFmpeg directly. It checks that

- both boundaries of the insert move by exactly six frames, with its source in-point and duration unchanged
- every frame of both versions is the right source frame, and the two versions differ only inside the union of the two insert ranges
- the dialogue is sample-identical between the versions and to the source, and the insert's own sound never leaks
- a retried request applies once, and a stale one is refused
- a range preview holds the same frames and samples as the full render
- both versions survive a server restart and replay through the SDK to the same states and the same bytes
- missing or changed media is named by hash and never replaced by another file
- the exported timeline has the same cut points, links that resolve, and a report that lists every loss

It also covers a 30000/1001 fps timeline with clips that fall between frames, a clip smaller than the canvas, a title over moving video, and opening an M0 project.

`tests/editable_type.rs` covers editable type. Over MCP alone, an agent lays out a logo, a headline and a right-to-left line, replaces one word of the headline and edits one path of the logo. The test checks that

- the named ranges before the edit keep their numbers, their text and their exact pixels; the one after it still selects the same word
- the other layers and the other paths report the same shaping, bounds and measured ink, and no pixel changes outside the edited word or path
- an edit that would cut through a named range is refused and says which
- undo restores each state and each frame byte for byte, and after a restart every revision replays through the SDK to the same pixels

The SDK tests check combining accents (composed and decomposed spellings give the same ink; stacked marks sit over their letter), ligatures (one cluster, one glyph, and off under tracking), kerning, Arabic joining forms and right-to-left order, a mixed-direction line with font fallback, that rendered ink matches the outlines edge for edge with nothing clipped, that a missing glyph is an error, how ranges follow insertions and deletions, exact placement of SVG paths, even-odd fill, every refusal of the SVG subset, and every stated limit.

`tests/motion.rs` covers motion on a quarter-size canvas. Over MCP alone, an agent builds a sequence with a headline that lands out of depth, squashes, opens its tracking and lets a camera through its first O, over a rule drawn by length; then changes MOTION to MOTIONLAB. The test checks that

- single frames asked for in a shuffled order, for both headlines, are the frames that played, and still are after a restart
- from some frame on the O's outline holds the whole canvas, the headline leaves no ink, and the frame equals the frame of a revision without the headline, pixel for pixel
- the two headlines differ only while the headline is on screen, and the sound not at all

The SDK tests work out every channel of every letter at every frame with their own arithmetic, and where depth, squash, tracking and the camera put each letter; check that a stroke grows from its start by the trimmed length; that removing, replacing and undoing a motion restore states and pixels; and every refusal, such as a camera target that no longer exists or depth behind the viewer.

`tests/incremental.rs` covers incremental rendering on a quarter-size canvas: two shots with a headline that lands out of a blur, a drawn rule, a second blurred line and a translucent layer overlapping both. Every incremental render in it is compared frame for frame with a clean one. The test checks that

- an edit to a layer of one shot draws exactly that layer's frames and takes the other shot from the cache, also over MCP and after a restart
- moving a clip, changing its source in-point and changing the sound never serve a frame or a sample from before the edit
- ranges, single frames, branches and undo share frames, and a clean render neither reads nor fills the cache
- the cache stays within its limit while a render runs, and truncated or altered entries are dropped and redrawn
- a blurred layer is the Gaussian of the sharp one, worked out separately, on black and over a picture, up to the canvas edge

## Try it

Stills:

```
cargo build
python3 scripts/demo.py --server target/debug/tomada-mcp --root out/demo
cargo run --example replay -- out/demo hello.toma frame-sdk-replay.png
cmp out/demo/frame-3-undone.png out/demo/frame-sdk-replay.png
```

`demo.py` is a standard-library MCP client. It places a title on the synthetic still, renders, inspects, edits, undoes, and prints the PNG paths and hashes. `replay` then reopens the project in a new process through the SDK, verifies the history and renders the head; `cmp` shows the two files are the same bytes.

The first cut:

```
cargo build --examples
python3 scripts/first_cut.py --server target/debug/tomada-mcp --make-media target/debug/examples/make_media --root out/first-cut
```

`first_cut.py` generates the synthetic media, builds both versions over MCP, and leaves them in `out/first-cut`: `v1.mp4` and `v2.mp4` to watch, `v1-cut.mp4` and `v2-cut.mp4` as previews around the cut, lossless `.mkv` files, and `v2.otio` with `v2.report.json`. To read the export back with the OpenTimelineIO reference library:

```
uv run --with opentimelineio python scripts/check_otio.py out/first-cut/v2.otio
```

**Kdenlive OTIO compatibility warning.** In 25.12.3, 26.08.3 and 26.12.0, saving the imported example lost the insert’s half-second source offset. The initial preview in 26.12.0 looked correct. Check the saved render at timeline frame 39. The insert should show source frame 30 (0.500 s). If it shows frame 0, the trim has been lost. In 26.08.3, manually trimming the insert back to the intended source range survived a save and reopen. Check audio and video grouping before moving clips.

To skip that import, `scripts/otio_to_kdenlive.py` writes a Kdenlive project straight from the export, with the trims in place. It is optional and checked with Kdenlive 26.08.3 only. See [scripts/otio_to_kdenlive.md](scripts/otio_to_kdenlive.md) for what it carries, what it refuses and how to render.

```
python3 scripts/otio_to_kdenlive.py out/first-cut/v2.otio out/first-cut/v2.kdenlive
```

Editable type:

```
python3 scripts/editable_type.py --server target/debug/tomada-mcp --root out/editable-type --check docs/editable-type
```

`editable_type.py` builds a card with a logo, a headline and an Arabic line over MCP, replaces one word, edits one path, undoes both, and compares its four PNGs with the ones in `docs/editable-type`. [docs/editable-type.md](docs/editable-type.md) explains text layers, ranges, vector layers, the SVG subset and the limits.

Motion:

```
python3 scripts/motion.py --server target/debug/tomada-mcp --make-media target/debug/examples/make_media --root out/motion
```

`motion.py` generates a ten-second plate, builds the sequence over MCP, changes the headline from MOTION to MOTIONLAB, renders both to `out/motion`, and checks seeks, a restart and the camera's pass through the O. [docs/motion.md](docs/motion.md) explains channels, tracks, the camera, strokes and the limits.

Incremental rendering:

```
cargo build --release --examples
python3 scripts/incremental.py --server target/release/tomada-mcp --make-media target/release/examples/make_media --root out/incremental
```

`incremental.py` renders a two-shot 1920 × 1080 sequence with an empty cache, a full one and none, edits one shot, and prints the times and what each render reused. [docs/incremental-rendering.md](docs/incremental-rendering.md) explains what is reused, clean renders, the cache, blur, the measurements and the limits. The other stories run with `--no-cache`, so each of their frames is drawn.

To drive the engine from an app or a script, see [docs/engine-process.md](docs/engine-process.md) and run `scripts/engine_smoke.py`, a complete client that checks a build end to end. It is written for Linux, macOS and Windows; only Linux runs are recorded so far.

To connect an agent, register the server with a workspace directory:

```json
{ "command": "/path/to/tomada-mcp", "args": ["--root", "/path/to/workspace"] }
```

`--root` may be given more than once; relative paths start at the first. Started without it, the server uses the Tomada app's project folders, or the current directory when the app has recorded none. Unless started with `--no-app`, it also reaches the folder of each project open in a running app, and `app_session` lists those projects, so an agent asked to edit "the project I have open" can find it. See [docs/engine-process.md](docs/engine-process.md#the-app-beside-the-server).

The server keeps composited frames in `.tomada-cache` inside the first root, up to 2 GiB. `--cache-dir <dir>` and `--cache-max-bytes <n>` change that; `--no-cache` turns it off.

## Operations

Each MCP tool is one variant of `tomada::Request` and one method on `Workspace`. Paths are relative to the workspace root.

| Tool | What it does |
| --- | --- |
| `project_create` | New project with a fixed canvas. Give `frame_rate` for a timeline. Revision 0. |
| `project_status` | A summary at a revision with its hash and counts. Pass `detail: "full"` for state, branches, embedded assets and linked media. |
| `asset_import` | Embed a PNG, an OTF/TTF font or an SVG of filled and stroked paths. Returns its SHA-256, which edits refer to. |
| `media_import` | Link a video or audio file by SHA-256 and index its frame times and samples. The file stays where it is. |
| `media_verify` | Read each media file whole and check it is the content imported: ok, missing or changed. |
| `media_peaks` | A media file's sound as peak levels: mixed to mono, one value per millisecond from 0 to 32767, for a range or as `columns` values. Kept in the cache, so the first call decodes and later ones read. Reads only. |
| `media_silences` | The quiet stretches of a media file's sound, under a threshold (default −40 dBFS) for at least a minimum time (default 0.3 s), with a count, total, longest and a one-line summary. From the same peaks. Reads only. |
| `edit_apply` | Commit a batch as one revision on a branch: `set_canvas`, `set_timeline_rates`, `set_target_duration`, `set_project_name`, `move_track`, `set_gain`, `remove_gain`, `set_clip_gain`, `set_fade`, `set_track`, `set_master_gain`, `set_duck`, `remove_duck`, `set_background`, `add_title`, `update_title`, `add_text`, `update_text`, `edit_text`, `set_range`, `remove_range`, `add_vector`, `update_vector`, `update_path`, `set_motion`, `remove_layer`, `add_clip`, `move_clip`, `trim_clip`, `split_clip`, `join_clips`, `set_transform`, `add_effect`, `update_effect`, `remove_effect`, `set_keyframe`, `move_keyframe`, `remove_keyframe`, `clear_keyframes`, `set_keyframes`, `add_transition`, `update_transition`, `remove_transition`, `remove_clip`. |
| `edit_undo` | Undo the newest edit on a branch not yet undone, as a new revision. |
| `edit_redo` | Make again the edit the newest undo took back, as a new revision. Fails with `nothing_to_redo` once a new edit has been made. |
| `branch_create` | Start a named version at any saved revision. |
| `history_list` | Every revision with its parent and stored operations, and every branch. |
| `timeline_inspect` | Where each clip lands on the output grid and which source frames and samples each run uses. No rendering. |
| `render_png` | Render a revision to a PNG inside the workspace: the layers at rest, or with `frame` one output frame of the timeline, motion included. `clean` draws it without the cache. |
| `render_range` | Render a time range with sound to `.mkv` (lossless) or `.mp4` (for viewing). Reports which frames were reused and which drawn. `clean` draws every frame. `branch` renders a branch's tip. With an MCP progress token it reports progress, and an MCP cancel stops it and removes the file ([docs/engine-process.md](docs/engine-process.md)). |
| `render_compare` | Render two revisions and report differing frames, affected frames and whether the sound is identical. |
| `render_verify` | Render a range incrementally and clean, and report whether every frame is identical. |
| `cache_status` | The frame cache: directory, limit, size and counts since the server started. |
| `cache_clear` | Delete every cached frame, all cached decoded sound and all cached peaks. |
| `render_audio` | Mix a range of the sound, or only some tracks, to a 32-bit float `.wav` cut at exact samples, at a fixed level or at one level that brings the whole programme to a loudness target under a true-peak ceiling. |
| `audio_measure` | Integrated loudness (BS.1770-4), true peak and sample peak of a range of the mix. Writes nothing. |
| `render_pcm_window` | Up to one second of a pinned revision's mix as raw float samples in the reply, for a player that schedules sound itself. Exactly the samples `render_audio` writes for that range, unless `exact` is false: a deep AAC start taken from a seek, which can draw substituted noise differently. |
| `audio_prewarm` | Decode up to 30 seconds of a pinned revision's sound into the cache ahead of a player, so its windows are read, not decoded. Cancellable. |
| `project_watch`, `project_unwatch` | For an app: be sent a notification when a project's branch moves or media is linked, whoever did it. |
| `timeline_diff` | What differs between two revisions, as whole clips to add and change and ids to remove. |
| `app_session` | The projects open in the Tomada desktop app, with the value to pass as `project` and the revision to edit from, and the folders this server may read and write. |
| `layer_inspect` | Ink bounds from pixels, outline bounds, line box, clipping. Text: runs, clusters and each named range. Vector: each path. With `frame`, the layer as posed at that frame and every evaluated motion value. |
| `timeline_export` | Write a cuts-only `.otio` timeline and report what it keeps. |
| `project_replay` | Rebuild from stored operations and verify every hash on every branch. |

Rules worth knowing:

- **Revisions.** Every edit names `expected_revision`, the tip of the branch it edits. If the tip has moved the edit is refused with `stale_revision` and the current tip.
- **Versions.** History is a tree. A branch is a named pointer to a tip; `main` exists from the start. To edit from an older revision, create a branch there. Other branches are never changed. There is no merge.
- **Atomic batches.** Operations are validated in order. If one fails, none are stored.
- **Retries.** A repeated `batch_id` returns the first result. The same id with different content is refused.
- **History.** Nothing is deleted. Undo appends a revision holding the inverse operations. Redo appends a revision holding the undone edit's own operations, and reaches the state hash that edit reached; it is available while undos are the last thing on the branch, one redo for each, and a redone edit can be undone again.
- **Paths.** Projects, imports and outputs must stay inside the workspace's roots after symlinks are resolved: the folders it was started with and, when it follows the app, the folder of each project the app has open. Outputs must end in `.png`, are written to a temporary file and renamed, and replace an existing file only with `overwrite: true` when that file is a plain PNG. The same holds for each kind of output. No output replaces the project file or a source file the project links, under any name that reaches it (a symlink, a hard link, another spelling of the path), whatever `overwrite` says.

## Timing

- **Exact time.** Times are seconds as a fraction of two integers. In JSON a time is an integer or a string such as `"3/2"`; frame rates are written the same way (`30`, `"30000/1001"`). Floats are refused.
- **Half-open clips.** A clip owns `start .. start + duration` and not the end instant. Output frame `k` is the instant `k / frame_rate`, so a clip covers frames `ceil(start × rate) .. ceil(end × rate)`. Sound follows the same rule on the sample grid. Rounding happens only there.
- **Source frames.** Each output frame shows the source frame whose own presentation timestamp is the latest one not after the source time. Frames are repeated or skipped to bridge frame rates, never blended.
- **Picture.** The highest video track with a clip at a given time fills the canvas, stretched if its size differs. With no clip, the still background or black shows.
- **Sound.** Picture and sound are separate clips. All audio tracks are summed into 32-bit float stereo. A clip is a whole-sample copy of its source, so a sample only one clip touches is that clip's sample, bit for bit. For a muted insert, add no audio clip.
- **Moves.** `move_clip` moves a clip in time (`start`, or `delta_frames`: -6 is six timeline frames earlier), to another track of its own kind (`track`), or both in one step. The clip keeps its id, source in-point, duration, level changes and fades. Where it lands must be free on that track, or nothing moves. A track's role, mute, solo and duck belong to the track, so the clip is heard as its new track is. The stored operation holds the resolved time, and the track when one was given.
- **Trims.** `trim_clip` moves one edge of a clip (`edge`: `start` or `end`) to a timeline time (`to`) or by frames (`delta_frames`) and leaves the rest where it is. Trimming the start moves `start` and `source_in` together, so everything the clip still plays stays at the same time from the same place in the source. The clip keeps its id, track, level changes and fades; a fade stays at its edge. A level change the new edge cuts into is shortened to the clip, or removed when nothing of it is left, and fades that no longer fit are shortened, the one at the trimmed edge first; the commit's `notes` say what changed, and an undo restores it exactly. A trim is refused, with nothing changed, only if it would leave no clip, reach before the timeline or outside the source, or overlap another clip on the track. For a picture and its sound, put one `trim_clip` for each in the same batch: both happen or neither, and one undo reverses both. The engine does not store which clips are linked.
- **Cuts.** `split_clip` cuts a clip in two at a timeline time (`at`) or frame (`frame`). The first clip keeps the id; the second takes `new_id` or a generated id that the stored operation reports. The two together play exactly what the one played: every frame and every sample is the one it was. The fade in stays with the first clip and the fade out with the second; a level change goes to the clip it lies in, and one the cut crosses is divided at the cut. A divided change with a ramp keeps its whole shape in both parts: each part stores how much of the change lies outside its clip (`cut_before`, `cut_after`), its ramps are measured from the whole change's ends, and `timeline_inspect` gives the whole change's samples (`whole_first_sample`, `whole_end_sample`). A trim into a part puts the ramp at the new edge and keeps the shape at the other, unless what is left of the whole change no longer holds both ramps, which are then shortened. A cut inside a fade is refused with nothing changed. `join_clips` makes one clip of two that a cut separates and that still meet on the timeline and in the source; it is what undo stores for a cut. For a picture and its sound, put one `split_clip` for each in the same batch.
- **Transforms.** `set_transform` sets where a video clip's picture is drawn: `x` and `y` are canvas pixels from the canvas centre to the clip's centre, `scale` is uniform (1 fills the canvas), `rotation` is degrees clockwise about the clip's centre, `opacity` is 0 to 1. Only the fields given change. A clip without a transform fills the canvas and hides the video tracks below it, exactly as before. A clip with one lets the tracks below show round it and through it, then the still background, then black. Setting all five fields back to their defaults removes the transform. It stays on the clip through `move_clip`, `trim_clip` and undo. Keyframes can animate it; see below.
- **Effects.** A video clip holds an ordered stack of effects, each with an id of its own: `add_effect`, `update_effect` (radius, bypass, place in the stack) and `remove_effect`. The one effect is `blur`: `radius` is 0 to 100 canvas pixels at the size the clip's framing gives, before its transform, so a clip at half scale shows half the blur. It is a Gaussian with σ = radius / 3 that repeats the picture's edge pixels past its edge, so a blurred clip that fills the canvas still fills it. Blurs in one stack draw as one, √(r₁² + r₂² + …), which may be at most 192, bypassed ones counted. A bypassed effect is kept and not drawn. Effects split with their clip, and clips with different effects are not joined. An engine older than the one that added them answers `newer_format` for a project that holds one.
- **Keyframes.** A video clip's `position` (`{x, y}`), `scale`, `rotation`, `opacity` and an effect's `radius` can take their values from keys: `set_keyframe` adds or changes one, `move_keyframe`, `remove_keyframe`, `clear_keyframes`, and `set_keyframes` replaces a whole lane. A key's `at` is seconds on the clip; trimming the start and splitting keep every key on its picture, and a key left outside the clip is kept. While a property has keys its static value is not used. Before the first key the property holds the first key's value, after the last the last's; between two keys the later key's `ease` carries it: `linear` p, `ease_in` p², `ease_out` 1−(1−p)², `smooth` 3p²−2p³. Each frame takes the value at its own time. Two halves of a split join again while their keys are as the split left them. See [docs/effects-keyframes-transitions.md](docs/effects-keyframes-transitions.md).
- **Dissolves.** `add_transition` with `transition: "dissolve"` puts a dissolve on a cut, where video clip `from` ends exactly where `to` starts on the same track: over `before` seconds before the cut and `after` seconds after it, `to` is drawn over `from` with an opacity rising linearly from 0 to 1. The cut and the clips' timing stay put, and sound is unchanged. Past the cut each clip plays on into its source, holding its edge frame where the source has none. `update_transition` changes a side, `remove_transition` removes it. An edit that separates the two clips removes the transition and a side that no longer fits its clip is shortened, each with a note in the commit, and undo puts them back. A cuts-only export lists each dissolve as dropped.
- **Ranges.** A requested range is widened to whole frames. Its sound starts at the first sample at or after its first frame, so adjacent ranges meet exactly.
- **Media.** A clip refers to media by SHA-256, read whole at import. Before every use the file is checked against a stamp of what it was then: its size and modified time, and when the time has moved, a fingerprint of its first, middle and last megabyte. A file edited in place so that all of those stay the same is not caught until `media_verify` reads it whole. A missing or changed file is an error naming the hash; importing the file again from its new place relinks it.

## Export

`timeline_export` writes OpenTimelineIO: one track per video and audio track, clips and gaps on the timeline's frame grid, and links to the original media, relative to the exported file unless `absolute_media_paths` is set. Each clip also carries its exact times in `metadata.tomada`. The report has four lists:

- `survived`: written with exact timing
- `approximated`: written, but the target may read it differently, such as a clip whose frame rate differs from the timeline's or whose times fall between frames
- `baked`: rendered into pixels or samples. A cuts-only export bakes nothing.
- `dropped`: not in the file, such as titles, the still background, scaling to the canvas and the canvas size

The export has been read back with the OpenTimelineIO 0.18 reference library. It has not yet been opened in an editing application.

## Rendering profile

- 8-bit sRGB-encoded values, straight-alpha source-over, no linearisation.
- The still is stretched to the canvas with exact bilinear weights. At equal size it is copied unchanged.
- Glyph outlines are flattened to 0.02 px and filled by exact area coverage. No hinting, no gamma adjustment. Each glyph is rasterised relative to its own tile, so moving a title by whole pixels changes no pixel values.
- Titles (`add_title`) use the character map and advance widths only: one line, no shaping. They render exactly as in M0, and refuse text that needs shaping.
- Text layers (`add_text`) are ordered by the Unicode bidirectional algorithm and shaped by HarfRust 0.16.2 with each font's default OpenType features. Positions stay in f64 until rasterising; there is no hinting and no pixel snapping.
- Vector paths are flattened to the same 0.02 px and filled by the same area coverage. Non-zero fills clamp the winding sum to one; even-odd fills fold it to parity. Each path is one tile, so a path's pixels do not depend on the other paths.
- Video is converted to RGB8 by FFmpeg with `scale=flags=accurate_rnd+full_chroma_int+bitexact,format=rgb24`, using the file's own colour tags. Rotation tags and non-square pixels are ignored and reported at import.
- Strokes are outlined (butt caps, mitre joins) and filled like any other path.
- A layer with a motion is posed for each frame from that frame's time alone and composited on every frame it is on screen.
- A video frame the size of the canvas with no title over it is passed through unchanged, without the compositor.
- A blurred layer is drawn alone into a 16-bit float layer, blurred in two passes with a Gaussian reaching three standard deviations, and laid over the picture.
- A composited frame may come from the frame cache. The cache is keyed by everything that decides the pixels, including the engine build and the adapter, and a cached frame is the frame a clean render draws.
- Lossless renders are Matroska with FFV1 and 32-bit float PCM. Matroska stores timestamps in milliseconds; frame order and count are exact. Viewing renders are H.264 (CRF 18, 4:2:0) with AAC.
- State and replay are exact everywhere. Pixel identity is promised for the same adapter and driver; each render reports the adapter it used. A preview frame that is a source frame as it is draws nothing and names no adapter; the GPU is not needed for it. `TOMADA_ADAPTER=<name substring>` picks one.

## Limits

- The SDK is the Rust crate, used in-process. There is no client SDK in another language and no long-running shared server; SQLite's write lock keeps concurrent writers consistent.
- **Project settings.** `set_canvas`, `set_timeline_rates`, `set_target_duration` and `set_project_name` are edits like any other: undone, redone, replayed and reported by `timeline_diff`. A canvas change keeps video framing and keeps titles and graphics at their pixel size and offset from the centre. A rate change moves no time: times are exact seconds, and each frame or sample belongs to the clip whose interval holds its start. Once a project holds one of these edits, an engine older than contract 0.24.0 refuses it with `newer_format`, even after the edit is undone; projects without them open in older engines as before. The same goes from contract 0.25.0 for `move_track`, and for a trim that shortened a level change or fade (an engine before 0.25.0 asked to undo such a trim says the file is damaged instead).
- No merging of versions. A project that holds a redo cannot be opened by an engine older than contract 0.12.0, which does not know that kind of revision. From 0.12.0 on, an engine that meets something only a newer engine writes fails with `newer_format` instead of calling the file corrupt.
- Cuts and levels only: no transitions, crossfades, speed changes, crops or picture-in-picture. Sound has clip level changes, linear fades, track roles, mute and levels, ducking under placed clips, and a master level; there are no buses, level-following ducking, equalisers, compressors or limiters, and none of these are written to the OpenTimelineIO export, whose report lists them as dropped. The one effect is a blur of a text or vector layer. Titles stay on screen for the whole timeline and do not move; text and vector layers move only through the channels in [docs/motion.md](docs/motion.md), and the timeline still ends with its last clip.
- Text is one line per layer, up to 512 characters, with no line breaking. SVG is filled and stroked paths only. [docs/editable-type.md](docs/editable-type.md) lists every limit.
- M0, M1, M2a and M2b projects open unchanged and render the same pixels. A project that uses motion, strokes or blur needs a build that knows them.
- Reuse is by whole frame, and cached frames are per adapter. Decoded sound is cached for `render_audio`, `audio_measure`, `render_pcm_window` and `audio_prewarm` only; a render with picture decodes its sound every time. [docs/incremental-rendering.md](docs/incremental-rendering.md) lists every limit.
- A clip's audio must be mono or stereo. A source with more channels is refused with the reason; there is no downmix. Sound at another rate than the timeline's, from 8 to 192 kHz, is resampled by the engine's own filter, the same bits on every platform; [docs/audio.md](docs/audio.md) describes it. A project that uses it needs contract 0.13.0.
- A frame is reached by decoding from the keyframe before it, in a new FFmpeg process, so a jump costs that process and up to one group of frames; the frames after it come from the same decoder, which is kept for the next request. A kept decoder is let go after one idle second; until then the engine has the file open, and on Windows the file cannot be renamed, moved or deleted. The first use of a file by a server hashes all of it to check it is the file that was imported, which takes about a second per half gigabyte. Each render mixes its whole audio range in memory.
- **Peaks.** `media_peaks` and `media_silences` read a media file, not a timeline: no clip, level or fade changes them. Times are plain seconds from the sound's first sample, on a millisecond grid; add the media's `source_start` for a clip's `source_in`, and write it as a fraction (12.345 s is `"12345/1000"`). The sound is mixed to mono as the mean of its channels, so sound in opposite phase on the two sides cancels; any number of channels is read. A level is the largest absolute sample of its millisecond, `round(min(peak, 1) × 32767)`, with no weighting or smoothing; a quiet stretch is a run of milliseconds at or under the threshold, so one click inside a pause splits it. The first call on a file decodes all of its sound in one pass, about 7 MB of levels kept for an hour; the levels are kept by the file's content and the decoder, so a moved, relinked or touched file reuses them. Without a cache only the last file's levels are kept, in memory. `format: "array"` returns at most 10,000 values. A call that finds the levels kept does not open the file; the first decode checks it against its stamp as any use does. Both tools are new in contract 0.26.0 and write nothing to the project, so a project opens in older engines as before.
- Media with video timestamps that do not increase is refused.
- FFmpeg is used as an installed program, not bundled.
- Embedded assets are limited to 16 MB each and 64 MB per project. Canvas sides are 16 to 4096 pixels. A render is limited to 216,000 frames.
- Asset and media imports are not part of the edit history.
- A read replays history from the nearest checked snapshot, or from the first revision when there is none. A commit stores a snapshot every 32 revisions and the file keeps the newest 8, so reading an old revision of a long history can still be slow. See [docs/history.md](docs/history.md).
- Tested on Linux with Mesa llvmpipe only. Windows and macOS are untested.

## Fixtures and licences

- `fixtures/still.png` is synthetic, generated by `examples/make_fixture.rs`.
- No video or audio is checked in. `examples/make_media.rs` generates the test media from FFmpeg's built-in test patterns and tone generators, with the same bytes on every run of one FFmpeg build.
- `fixtures/mark.svg` and `fixtures/underline.svg` are synthetic and written by hand for the tests.
- `fixtures/fonts/Inter-Bold.otf` is Inter 4.1 by The Inter Project Authors, from <https://github.com/rsms/inter/releases/tag/v4.1>, under the SIL Open Font License 1.1. The licence is in `fixtures/fonts/LICENSE-Inter.txt`.
- `fixtures/fonts/NotoSansArabic-Bold.ttf` is Noto Sans Arabic Bold (unhinted static TTF) by The Noto Project Authors, from <https://github.com/notofonts/notofonts.github.io/tree/main/fonts/NotoSansArabic>, under the SIL Open Font License 1.1. The licence is in `fixtures/fonts/LICENSE-NotoSansArabic.txt`.
- `fixtures/fonts/NotoSerif-Bold.ttf` is Noto Serif Bold (unhinted static TTF) by The Noto Project Authors, from <https://github.com/notofonts/notofonts.github.io/tree/main/fonts/NotoSerif>, under the SIL Open Font License 1.1. The licence is in `fixtures/fonts/LICENSE-NotoSerif.txt`.
- The fonts are unmodified. Shaping uses [HarfRust](https://github.com/harfbuzz/harfrust) (MIT), with `unicode-bidi`, `unicode-script` and `unicode-segmentation` (MIT or Apache-2.0); SVG is read with `roxmltree` (MIT or Apache-2.0).
