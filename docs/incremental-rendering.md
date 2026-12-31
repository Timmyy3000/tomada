# Incremental rendering

M2c lets a render reuse frames that an earlier render already drew. Change one shot and render again: the frames the edit could not have touched come from a cache, and only the others are composited. The same holds for a preview of part of the timeline, a seek to one frame, another branch, an undo and a new server process.

A reused frame is the frame a clean render draws. The tests and `render_verify` compare them bit for bit. A graphics card can itself draw a 4K frame a hair differently the next time: see [the rendering profile](reference.md#rendering-profile).

## Try it

```
cargo build --release --examples
python3 scripts/incremental.py --server target/release/tomada-mcp --make-media target/release/examples/make_media --root out/incremental
```

`incremental.py` builds a two-shot 1920 × 1080 sequence over MCP: a headline that lands out of a blur over a drawn rule in the first shot, a blurred line in the second, a caption over both. It renders with an empty cache, a full cache and no cache and compares them; edits the second shot and checks that only that line's frames are drawn; has the engine verify the result; seeks; restarts the server; and prints the times and what each render reused.

## What is reused

Only **composited frames** are cached: frames where the engine draws layers over a picture. Each is stored under a key made from everything that decides its pixels:

- this build of the engine and the graphics adapter, backend and driver
- the canvas size and frame rate
- what is under the layers: black, the still, or one source frame of one media file (the file's hash, the frame's index, the decoder)
- every effect file drawn on a clip: its hash, its values at that frame, and the time and seed when it reads them
- every layer that shows at that frame, as stored, in drawing order, with how many pictures it is over; and, for a layer with a motion, the frame number, because a motion is evaluated from time; for a layer with keyframes and no motion, what its keys come to at that frame

Revision numbers, branch names, clip ids, where a clip sits on the timeline and the range being rendered are *not* in the key. So a frame is reused whenever the same picture is asked for again, however it is reached:

| After | Reused |
| --- | --- |
| Rendering the same revision again, any range of it, or one frame of it | Everything already drawn |
| An edit to a layer | Every frame that layer is not on screen for |
| Moving, trimming or replacing a clip | Frames whose source frame and layers are unchanged, such as the other shots |
| Moving a clip under static layers | Its frames too, at their new place: the pictures are the same |
| Undo, or a branch at an older revision | Whatever those revisions already drew |
| Restarting the server | Everything; the cache is on disk |

A layer without a motion or a time of its own is on screen for the whole timeline, so editing it redraws every composited frame. A layer with a motion is on screen for its span only, and an edit to it redraws that span. Layers are not attached to clips: a "shot" is reused because none of its frames show the edited layer, not because the engine knows about shots.

Two more things are never cached, because they are cheaper to make again than to store:

- **Direct frames.** A source frame the size of the canvas with nothing over it, or black, is passed through without the compositor. It is counted as `direct`.
- **Sound.** Every render mixes its audio from the source files.

Media is checked on every render, cached or not: each file a range shows is found and its hash verified before any frame is used, and a missing or changed file is the same error either way.

## Reading what a render did

`render_range`, `render_png` with `frame`, and each side of `render_compare` return `reuse`:

```json
{ "mode": "incremental", "reused": 120, "rendered": 60, "direct": 0,
  "reused_frames": [[0, 105], [165, 180]], "rendered_frames": [[105, 165]] }
```

Every frame of the range is in exactly one count. Ranges are `[first, end)` output frames. `reused` includes frames repeated from the frame before within one render when nothing they show changed.

## Clean renders

A clean render neither reads nor fills the cache. Use it when the result has to be drawn from the project alone.

| | Incremental (default) | Clean |
| --- | --- | --- |
| MCP | `render_png`, `render_range`, `render_compare` | the same with `"clean": true`, or a server started with `--no-cache` |
| SDK | `render_range`, `render_frame_png`, `render_frame_pixels`, `render_compare` | `render_range_clean`, `render_frame_png_clean`, `render_frame_pixels_clean`, `render_compare_clean`, or `Workspace::without_cache` |

`render_verify` renders a range both ways and compares every frame. It returns `identical`, the two frame hashes, the ranges that differ, and the reuse of the incremental pass. Entries behind a differing frame are deleted. A difference is an engine fault, except where the card draws a few pixels of a 4K frame off by 1 of 255, which is harmless.

`project_replay` is unchanged and does not render: it rebuilds every state from the stored operations and checks the hashes.

## The cache

| | |
| --- | --- |
| Where | `.tomada-cache` inside the workspace root. `--cache-dir <dir>` (SDK: `CacheConfig.dir`) names another directory. It holds a `CACHEDIR.TAG`, so backup tools skip it. |
| Entry | One file per frame: the key, the size, the pixels as a lossless PNG and a SHA-256 of that PNG. About 0.5 MB per 1920 × 1080 frame in the story above; photographic footage is larger. |
| Checks | Every entry is checked against its key, size and hash each time it is read. One that fails is deleted and the frame is drawn. Writes go to a temporary file and are renamed. |
| Limit | 2 GiB by default; `--cache-max-bytes <n>` (SDK: `CacheConfig.max_bytes`). When a new frame would pass the limit, the least recently used entries are deleted first. Frames the running render is about to read are kept; if they leave no room, the new frame is not stored. The directory never exceeds the limit. |
| Tools | `cache_status`: directory, limit, bytes, entries, and counts since the server started. `cache_clear`: delete every entry. |
| Safety | Deleting the directory, or any file in it, at any time costs only time. The project file never refers to it. |

A change of engine build, adapter or driver changes every key. Old entries are then never read and leave by the size limit, or by `cache_clear`.

## Blur

`blur` is a motion channel on text and vector layers: a Gaussian blur of the whole layer, as it is posed at that frame, with the channel's value as the standard deviation in pixels.

```json
{ "op": "set_motion", "layer": "title", "motion": { "start": 1, "duration": 3,
  "blur": { "base": 24, "tracks": [{ "amount": -24, "start": 0, "duration": 1, "ease": "linear" }] } } }
```

- 0 is sharp and draws exactly the unblurred layer. Negative values count as 0. An edit whose tracks could take the value above 64 is refused.
- The layer is drawn alone, blurred with a kernel reaching three standard deviations, and laid over the picture with its opacity. The blur spreads past the layer's outlines and is cut at a margin beyond the canvas edge, never at the layer's own box.
- It belongs to the whole layer; `stagger` is ignored.
- Being a motion channel it needs a timeline. A blur that does not change is a channel with only a `base`.

Measured against a Gaussian worked out separately, the result is within 1 level of 255 on black and within 1.5 over a picture, where the adapter's 8-bit blending rounds.

## Measured

One machine, one adapter: Mesa llvmpipe 25.2 (a CPU rasteriser) on a 6-core server, release build, 1920 × 1080 at 30 fps, 180 frames, every frame composited, lossless output. `scripts/incremental.py` printed these.

| Full render | Seconds | Per frame |
| --- | --- | --- |
| No cache | 56.1 | 312 ms |
| Empty cache (draws and stores) | 49.3 | 274 ms |
| Full cache | 13.2 | 73 ms |
| After an edit to one line of the second shot (60 of 180 frames drawn) | 29.8 | |
| Full cache, new server process | 15.1 | |
| The first revision again | 10.3 | |

| One frame | Seconds |
| --- | --- |
| Not cached | 1.1 to 1.5 |
| Cached | 0.16 to 0.23 |

Ten frames without the cache took 3.1 s with no blur, 4.3 s with a 24 px blur easing out and 4.8 s at 48 px.

What these do not show: with a full cache the remaining time is decoding the cached frames, hashing and the FFV1 encode, so a fully cached render is about four times faster here, not instant. Storing a frame costs little next to drawing it on this adapter; on a fast GPU the balance will differ and has not been measured. Run-to-run variation on a shared server is several percent.

## Limits

| | |
| --- | --- |
| Granularity | A whole frame. Layers are not cached separately, so one changed layer redraws the frame. |
| Static layers | A layer without a motion is on every frame; editing it redraws every composited frame. |
| Sound | Not cached. |
| Direct frames | Not cached, and still decoded. |
| Decoding | Still starts at the beginning of a file. A render that needs one uncached frame late in a clip decodes up to it; decoding stops after the last frame it needs. |
| Adapters | Entries are per adapter and driver. A cache is not shared between machines with different ones. |
| Processes | Two servers on one cache are safe: entries are immutable and verified. Each enforces the limit from its own view, so together they can pass it for a while. |
| Storage | Lossless frames are large: 2 GiB holds roughly 4,000 frames at 1920 × 1080 like those above. |
| Blur | Whole layer, text and vector layers only, up to 64 px, through the motion channel only. No blur of clips, titles or the still; no directional or per-letter blur. |
| Preview | Still files and single frames. There is no playback surface. |
| Tested | Linux with Mesa llvmpipe only. |

## A film larger than the cache

An export stores its frames until they fill the cache, and then no more: the first part of the film stays, and what other films left goes first. Exported again, that part is read and the rest is drawn. A film that fits is kept whole. A frame that is a fifth smaller than the largest one kept, as a plain card after footage, takes its place, so that more are kept. To see that, one frame in sixteen is still packed.

## Who makes the colours

A decoder gives a video's frames as a plane of brightness and two of colour, mostly at half the size. FFmpeg's scaler makes RGB8 of them in whole numbers. In an export the graphics card can do that instead: the planes go to the card as they are, for most video half as many bytes, and a shader does the scaler's sums. They are the same sums, so a frame has the same key whoever made its colours, and either finds what the other left in the cache. The tests compare every pixel, on a processor that draws in a card's place.

The card does it when all of this holds; otherwise FFmpeg does, as it does for previews and sheets:

- The range draws at least 120 frames' worth of 1080p from the file.
- Every frame read from the clip is drawn. One that goes out as it is needs its RGB8 here.
- The samples are 4:2:0, 4:2:2 or 4:4:4 in 8 bits, 4:2:0 or 4:2:2 in 10, or 4:2:0 in 12, without transparency, and the file's matrix is known.
- FFmpeg, asked once for each such kind of samples with a small trial picture, makes of it what the engine's own sums say.
- The card, tried once in a process on a device of its own with trial pictures of every kind, gives those sums too, takes at most 5 ms for a frame of 1080p, and is not a processor posing as one.

A file can change its form on the way, from limited to full range, say. FFmpeg says of each frame what it is. At the first that is not what the file began with, the clip is read once more from its start by the command that is used without the card, and that engine does not try the file again.

The file, the trial frame and the card are asked beside the render, which waits for the answers two seconds at most, and only where a decoder is opened that could use them. While a card is tried, a small file `card-….trying` lies in `cards` in Tomada's [local data folder](engine-process.md), or beside the cache where that folder takes none. A driver that takes the engine or the computer down leaves it behind. The card is then left alone, and FFmpeg makes the colours. An engine that is stopped by force in just that moment leaves the file too, so after a week the card is tried once more. A second file, `card-….again`, says so. If that trial ends the same way, both stay until they are deleted or the driver is another. An engine that finds no place for the file doesn't try the card.

`src/yuv.rs` has the sums, `src/yuv_pass.rs` the card's part.
