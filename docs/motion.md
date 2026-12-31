# Motion

M2b lets a text layer and a vector layer move. A headline can arrive out of depth letter by letter, squash as it lands, open its tracking, and hand the frame to a camera that zooms into one of its letters. A stroked SVG path can be drawn by length. The layers stay editable: change the wording and the same motion plays over the new line.

To move, scale, turn or fade a layer as a whole, use [keyframes](moving-graphics.md). They work together with a motion, which comes first.

Motion is evaluated, never simulated. Each frame is worked out from the authored motion, the shaped line and the frame's time, with no state carried from one frame to the next. Seeking to a frame, playing up to it, and rendering it after a restart give the same picture.

## Try it

```
cargo build --examples
python3 scripts/motion.py --server target/debug/tomada-mcp --make-media target/debug/examples/make_media --root out/motion
```

`motion.py` generates a ten-second 1920 × 1080 plate and builds the sequence over MCP: a fixed caption, a rule drawn under the headline, and the headline MOTION, which lands, opens up and lets the camera through its first O. It then inserts three letters to make MOTIONLAB and renders both. It leaves `motion.mp4` and `motionlab.mp4` to watch and lossless `.mkv` files in `out/motion`, and checks that

- single frames asked for in a shuffled order are the frames that played, for both headlines
- part of the range rendered alone holds the same frames
- the whole frame ends up inside the O's opening, for both headlines, and stays there
- a new server process renders the same bytes

On Mesa llvmpipe the run takes about seven minutes; a frame with moving type costs about a quarter of a second at this size.

## Authoring a motion

`add_text` and `add_vector` take an optional `motion`. `set_motion` replaces or removes (`null`) the motion of an existing layer. Motion needs a timeline: create the project with `frame_rate`.

```json
{ "op": "add_text", "id": "title", "text": "MOTION", "font": "<sha256>", "size_px": 176, "x": 960, "y": 600, "align": "center",
  "ranges": [{ "id": "o", "start": 1, "end": 2 }],
  "motion": {
    "start": 1, "duration": 7,
    "depth":    { "base": 1200, "tracks": [{ "amount": -1200, "start": 0, "duration": "4/5", "stagger": "2/15", "ease": { "out": 3 } }] },
    "opacity":  { "base": 0,    "tracks": [{ "amount": 1,     "start": 0, "duration": "4/5", "stagger": "2/15", "ease": "linear" }] },
    "squash":   { "base": 1,    "tracks": [{ "amount": -0.32, "start": "4/5", "duration": "3/5", "stagger": "2/15", "ease": { "wobble": { "cycles": 1 } } }] },
    "tracking": { "base": 0,    "tracks": [{ "amount": 24,    "start": "11/5", "duration": "3/2", "ease": "linear" }] },
    "projection": { "vanish_x": 960, "vanish_y": 540, "focal": 1000 },
    "camera": { "scale": { "base": 1, "tracks": [{ "amount": 60, "start": "24/5", "duration": "13/6", "ease": { "in": 3 } }] },
                "target": { "range": "o" } }
  } }
```

**Span.** `start` is the timeline time at which the layer appears and the motion's clock reads zero. `duration` is how long it stays; without one it stays to the end. A layer with a motion is on screen for output frames `ceil(start × rate) .. ceil((start + duration) × rate)`, the same rule clips follow. A layer without a motion is on screen for the whole timeline, unless it has a [time of its own](moving-graphics.md#time-on-screen); a motion on such a layer takes no `start` or `duration`, and its clock starts when the layer appears.

**Channels.** A channel is `base` plus its tracks. A track adds `amount × ease(p)`, where `p` runs from 0 to 1 over `start .. start + duration` on the motion's clock and holds at the ends. A zero `duration` is a step. Times are exact seconds, written like every other time (`"4/5"`); amounts are plain numbers.

**Stagger.** `stagger` delays a track per element: per cluster of a line, counted from the left, or per stroked path in paint order. Tracking and camera scale belong to the whole layer and ignore it.

**Eases.** `"linear"`; `{"in": n}` is `p^n`; `{"out": n}` is `1 − (1−p)^n`; `{"in_out": n}` is `in` for the first half and `out` for the second; `{"wobble": {"cycles": c}}` is `sin(2π·c·p)·(1−p)`, a decaying swing that returns to where it started. `n` is 1 to 8.

| Channel | Layer | Rest | Meaning |
| --- | --- | --- | --- |
| `depth` | text | 0 | Pixels behind the picture plane, per cluster. The cluster is scaled toward the vanishing point by `focal / (focal + depth)`. |
| `opacity` | text | 1 | Per cluster, clamped to 0..1, multiplied by the layer's opacity. |
| `squash` | text | 1 | Vertical scale per cluster, about the baseline. |
| `tracking` | text | 0 | Pixels added between clusters, on top of the layer's `tracking_px`. A centred line spreads about its middle. |
| `camera.scale` | text | 1 | Zoom of the whole line about the centre of one cluster's resting ink. |
| `trim` | vector | 1 | Fraction of each stroked path drawn, from its start, by length. |
| `blur` | text, vector | 0 | Softness: a Gaussian blur of the whole layer, the same to all sides ([motion blur](effects-keyframes-transitions.md#motion-blur) is `set_shutter`), standard deviation in pixels, 0 to 64. See [incremental-rendering.md](incremental-rendering.md#blur). |

`projection` defaults to the canvas centre and a focal length of 1000 px.

**Order.** Each cluster is placed on the tracked line, squashed about its baseline, projected toward the vanishing point, then scaled by the camera. The layer's keyframes then scale, turn and move the whole of it, and blur comes last: see [the order](moving-graphics.md#the-order).

### The camera's target

The camera looks at exactly one cluster, named in one of three ways:

- `{"range": "o"}`: a named range of the layer that covers exactly one cluster. The target follows the range through edits to the wording. This is the one to use for a headline that will change.
- `{"text": "O", "nth": 0}`: the nth cluster, from the left and from zero, whose text is exactly this.
- `{"cluster": 1}`: the cluster at this position from the left.

An edit that leaves the target unresolved is refused: removing the range, deleting its letter, or changing the text so that the nth match no longer exists.

### Strokes

The SVG subset now takes strokes: `stroke`, `stroke-width`, `stroke-opacity`, `stroke-linecap`, `stroke-linejoin` (`miter`, `round`, `bevel`; a mitre beyond `stroke-miterlimit` is bevelled), and `stroke-dasharray` with `stroke-dashoffset`. Caps, round and bevelled joins and dashes are new in contract 0.56.0. A stroke is outlined into a filled shape and rasterised like every other path, after its path's fill. `trim` draws the first fraction of each stroked path's length; a layer with no stroked path refuses a `trim`. Dashes and the gaps between them count alike, so they stay where they are while the line is drawn, and its end has the path's cap. Each subpath begins the dashes anew, `pathLength` is what they are counted in when the path has one, and round a closed path the last dash goes on into the first.

```json
{ "op": "add_vector", "id": "rule", "svg": "<sha256>", "x": 0, "y": 0, "scale": 1,
  "motion": { "start": 1, "duration": 7, "trim": { "base": 0, "tracks": [{ "amount": 1, "start": 2, "duration": "3/2", "ease": "linear" }] } } }
```

## Seeing a frame

- `render_png` with `frame` renders that output frame of the timeline: clips, layers and motion. Its `pixels_sha256` equals `frame_hashes[frame]` of a `render_range` over the same revision. Without `frame` it renders the layers at rest over the still background, as before.
- `render_range` with `frame_hashes: true` returns one hash per frame.
- `layer_inspect` with `frame` measures the layer as posed at that frame and adds `motion`: the local frame, the frames the layer is on screen for, tracking, camera scale, centre and target, and for each cluster its depth, opacity, squash, perspective and where its outline box lands. A vector layer reports each stroked path's length and drawn fraction. `fingerprint` hashes every evaluated number bit for bit.

Ink is measured at full opacity, so `ink_pixels` says where the letters are even while they are transparent. The camera is through a letter when that letter's outline box holds the whole canvas and the layer's `ink_pixels` is zero.

## Determinism

The evaluator uses only additions, multiplications, divisions, integer powers and its own sine, so the evaluated values are the same bits on every machine. Authored times are exact fractions; they become floating point once, when a frame's local time is read. The state at a revision and the values in an inspection are exact everywhere. Pixel identity is promised for the same adapter and driver, as for every other render.

## Limits

| | |
| --- | --- |
| Layers | Text and vector layers. Titles (`add_title`), clips and the background do not move. |
| Channels | Those in the table. Position, scale, rotation and opacity of a whole layer are [keyframes](moving-graphics.md). No colour channels; no keyframed paths. |
| Tracks | Up to 16 per channel. Times within ±86,400 s; values within ±1,000,000. |
| Depth | Must stay in front of the viewer: `depth > −focal` over the whole motion, checked at commit from the tracks' bounds. |
| Camera | Scale only, about one cluster; it stays above zero and at most 100,000. One camera per layer, and it moves that layer alone. |
| Line | Clusters are counted line by line from the top, and in a line in visual order, left to right, also for right-to-left text. A stagger, and the `cluster` or `nth` of a camera, count so. Tested with left-to-right Latin. |
| Kerning | Stays on. A moving line keeps its font's kerning; animated tracking turns optional ligatures off, as static tracking does. |
| Strokes | At most 100,000 dashes a path. Dash lengths are plain numbers, not percent. A stroke under a transform that skews or scales unevenly is refused. |
| Timeline length | A motion does not extend it. A layer with a duration of its own does: see [moving graphics](moving-graphics.md#time-on-screen). |
| Background | No animated crop, pan or scale of a clip. |
| Speed | A frame with a moving layer is composited once, about 0.23 s per 1920 × 1080 frame on Mesa llvmpipe, and then kept in the frame cache. See [incremental-rendering.md](incremental-rendering.md). |
| Export | `timeline_export` drops motion along with its layer and says so. |
| Projects | Contract 0.5.0 (0.4.0 before blur and the cache tools). A project that uses motion or strokes needs M2b or later; one that uses blur needs this build. Earlier projects open unchanged and render the same pixels. |
