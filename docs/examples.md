# Examples

Run these commands from the repository root after installing the [build requirements](development.md). Use a new output directory for each run.

## Stills

```
cargo build
python3 scripts/demo.py --server target/debug/tomada-mcp --root out/demo
cargo run --example replay -- out/demo hello.toma frame-sdk-replay.png
cmp out/demo/frame-3-undone.png out/demo/frame-sdk-replay.png
```

`demo.py` is a standard-library MCP client. It places a title on the synthetic still, renders, inspects, edits, undoes, and prints the PNG paths and hashes. `replay` then reopens the project in a new process through the SDK, verifies the history and renders the head; `cmp` shows the two files are the same bytes.

## The first cut

```
cargo build --bin tomada-mcp --examples
python3 scripts/first_cut.py --server target/debug/tomada-mcp --make-media target/debug/examples/make_media --root out/first-cut
```

`first_cut.py` generates the synthetic media, builds both versions over MCP, and leaves them in `out/first-cut`: `v1.mp4` and `v2.mp4` to watch, `v1-cut.mp4` and `v2-cut.mp4` as previews around the cut, lossless `.mkv` files, and `v2.otio` with `v2.report.json`. To read the export back with the OpenTimelineIO reference library:

```
uv run --with opentimelineio python scripts/check_otio.py out/first-cut/v2.otio
```

**Kdenlive OTIO compatibility warning.** In 25.12.3, 26.08.3 and 26.12.0, saving the imported example lost the insert’s half-second source offset. The initial preview in 26.12.0 looked correct. Check the saved render at timeline frame 39. The insert should show source frame 30 (0.500 s). If it shows frame 0, the trim has been lost. In 26.08.3, manually trimming the insert back to the intended source range survived a save and reopen. Check audio and video grouping before moving clips.

To skip that import, `scripts/otio_to_kdenlive.py` writes a Kdenlive project straight from the export, with the trims in place. It is optional and checked with Kdenlive 26.08.3 only. See [scripts/otio_to_kdenlive.md](../scripts/otio_to_kdenlive.md) for what it carries, what it refuses and how to render.

```
python3 scripts/otio_to_kdenlive.py out/first-cut/v2.otio out/first-cut/v2.kdenlive
```

## Editable type

```
python3 scripts/editable_type.py --server target/debug/tomada-mcp --root out/editable-type --check docs/editable-type
```

`editable_type.py` builds a card with a logo, a headline and an Arabic line over MCP, replaces one word, edits one path, undoes both, and compares its four PNGs with the ones in `docs/editable-type`. [docs/editable-type.md](editable-type.md) explains text layers, ranges, vector layers, the SVG subset and the limits.

## Motion

```
python3 scripts/motion.py --server target/debug/tomada-mcp --make-media target/debug/examples/make_media --root out/motion
```

`motion.py` generates a ten-second plate, builds the sequence over MCP, changes the headline from MOTION to MOTIONLAB, renders both to `out/motion`, and checks seeks, a restart and the camera's pass through the O. [docs/motion.md](motion.md) explains channels, tracks, the camera, strokes and the limits.

## Incremental rendering

```
cargo build --release --bin tomada-mcp --examples
python3 scripts/incremental.py --server target/release/tomada-mcp --make-media target/release/examples/make_media --root out/incremental
```

`incremental.py` renders a two-shot 1920 × 1080 sequence with an empty cache, a full one and none, edits one shot, and prints the times and what each render reused. [docs/incremental-rendering.md](incremental-rendering.md) explains what is reused, clean renders, the cache, blur, the measurements and the limits. The other stories run with `--no-cache`, so each of their frames is drawn.

## Connecting a client

To drive the engine from an app or a script, see [docs/engine-process.md](engine-process.md) and run `scripts/engine_smoke.py`, a complete client that checks a build end to end. It is written for Linux, macOS and Windows; only Linux runs are recorded so far.

To connect an agent, register the server with a workspace directory:

```json
{ "command": "/path/to/tomada-mcp", "args": ["--root", "/path/to/workspace"] }
```

`--root` may be given more than once; relative paths start at the first. Started without it, the server uses the Tomada app's project folders, or the current directory when the app has recorded none. Unless started with `--no-app`, it also reaches the folder of each project open in a running app, and `app_session` lists those projects, so an agent asked to edit "the project I have open" can find it. See [docs/engine-process.md](engine-process.md#the-app-beside-the-server).

The server keeps composited frames in `.tomada-cache` inside the first root, up to 2 GiB. `--cache-dir <dir>` and `--cache-max-bytes <n>` change that; `--no-cache` turns it off.
