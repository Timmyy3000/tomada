# Captions (contract preview)

**Status: slice 1 shipped in contract 0.35.0; slices 2 and 3 are a
preview.** This page fixes the shapes of captions so an app and an agent can
be built against them while the engine is written. It ships in three slices:
1. the caption track, its ops, captions burned into rendered frames, and
   sidecar files (`.srt`, `.vtt`);
2. `transcribe_track`, local speech recognition, with progress and cancel;
3. helpers for turning words or an SRT file into cues, if the app should not
   own them (*open*).

Each slice takes the next minor contract version when it ships. The new
timeline field and ops are a format change: an older engine opening a
project that uses them answers `newer_format`.

Behaviour marked *open* may still change, and the change will be noted here.

## Where it lives in the state

A timeline has at most one caption track, `timeline.captions`. It is absent
until something makes one.

```jsonc
"captions": {
  "cues": [
    { "id": "c1", "start": "1", "end": "37/15", "text": "Welcome back.", "heard": "Welcome back" },
    { "id": "c2", "start": "13/5", "end": "4", "text": "Today: three cuts.",
      "style": { "position": "top" } }
  ],
  "style": { "size": 72, "weight": 600, "position": "bottom", "background": "none" },
  "hidden": false,          // left out when false
  "locked": false,          // left out when false
  "source": { "track": 0, "stamp": "…" }   // left out unless set
}
```

**Cues**
- `start` and `end` are exact timeline seconds, start inclusive and end
  exclusive, like every other time in the engine. An app that works in
  frames sends frame multiples (`k / frame_rate`).
- Cues are kept in time order and never overlap. A removed cue leaves a gap.
  In a batch only its result counts: see [several cues in one
  edit](#several-cues-in-one-edit).
- `text` is what is shown. It may hold line breaks (`\n`), but no blank
  line and no break at its start or end, and no other control character.
- `heard` is what recognition produced, kept apart from corrections. It is
  absent for typed or imported cues. The engine stores it and never shows it.
- `style` holds this cue's own style fields, over the track's. Absent: the
  track's style.

**Style**

| Field | Values | Default |
|---|---|---|
| `font` | the media hash of a font imported with `asset_import` | the engine's bundled DM Sans |
| `weight` | 400, 500, 600, 700: the weight of the bundled fonts; an imported font is drawn as it is | 600 |
| `size` | pixels at the canvas size, 8 to 400 | 72 |
| `position` | `bottom`, `middle`, `top` | `bottom` |
| `background` | `none` (text with a shadow) or `box` (a contrast backing) | `none` |
| `color` | `#rrggbb`: the letters | `#ffffff` |
| `outline_color` | `#rrggbb`: the outline | `#000000` |
| `outline_width` | pixels at the canvas size, 0 to 200: how far the outline reaches past the letters. 0 is no outline | 0 |

`color`, `outline_color` and `outline_width` are new in contract 0.50.0. Each
is set, inherited and cleared by itself. An `outline_color` alone draws
nothing, because the width is 0 until one is given. A cue with
`outline_width` 0 has no outline, also when the track has one. A style that
names none of the three is stored and drawn as it was before them; a project
that uses one answers `newer_format` in an older engine.

A style field given as `null` clears it. A cue's own field then inherits the
track's, and a track's goes back to the default in this table. In
`set_captions` a cue style field that is `null` or left out inherits the
track's; a cue style with no field left is no style, so leave it out.

**Track**
- `hidden` keeps the cues and leaves them out of renders. Sidecar files still
  hold them.
- `locked` refuses every cue edit, every style edit and `set_captions` until
  it is unlocked. `set_caption_track` always works, for the eye and the lock.
- `source` names the audio track a transcription came from, and a stamp of
  what that track played then. `set_captions` stores the `source` it is
  given as it is. In slice 2, `transcribe_track` returns
  `source: { track, stamp }` taken when its job starts, for the app to pass
  on, and `timeline_inspect` reports `captions_stale: true` when the track
  now plays something else. The stamp is the engine's; an app passes it on
  and never computes its own.

## Ops

```jsonc
// The whole track at once: an import, a transcription, or null to remove it.
// Cues may come in any order and are stored in time order; a cue without an
// id takes one. "cues": [] is a track with no cues.
{ "op": "set_captions", "captions": { "cues": [ … ], "style": { … } } }
{ "op": "set_captions", "captions": null }

// One cue. id is optional on add; it is assigned and returned when omitted.
{ "op": "add_cue", "start": "5", "end": "6", "text": "Hello.", "id": "c3" }
{ "op": "update_cue", "id": "c3", "text": "Hello!", "end": "13/2" }   // only the fields given change
{ "op": "remove_cue", "id": "c3" }

// Style for all cues, or one cue's override with "cue". reset puts that scope
// back: the track's style to the defaults, or a cue's override removed.
{ "op": "set_caption_style", "size": 64, "background": "box" }
{ "op": "set_caption_style", "cue": "c2", "position": "top" }
// Yellow letters with a black outline for all, and none round one cue.
{ "op": "set_caption_style", "color": "#ffd400", "outline_color": "#000000", "outline_width": 8 }
{ "op": "set_caption_style", "cue": "c2", "outline_width": 0 }
{ "op": "set_caption_style", "cue": "c2", "reset": true }
// null clears one field's override, so the next level shows: a cue's field
// inherits the track's, a track's goes back to its default (font: DM Sans).
// Stored as "clear": ["font"], which engines before 0.36.1 refuse as newer.
{ "op": "set_caption_style", "cue": "c2", "font": null }
{ "op": "set_caption_style", "font": null, "size": null }

// The track's eye and lock.
{ "op": "set_caption_track", "hidden": true }
```

`add_cue` makes the track, in the default style, when there is none.

These ops are refused with `invalid_op` when any of the following holds:
- a cue has no text (no character that is not Unicode White_Space), more
  than 1000 characters (Unicode scalar values), a blank line, a line break
  at its start or end, a control character other than `\n`, a start
  before 0, or a start or end after 1,000,000 s or with a denominator over
  1,000,000;
- a cue's text has a character that none of its fonts has. The fonts are the
  cue's `font`, then the track's, then the bundled DM Sans, then the bundled
  Noto Sans, which adds Greek, Cyrillic and Vietnamese. A `\n` needs no
  glyph. The message names the character and its script. A style change
  that changes a font checks every cue it reaches;
- a style names a font that is not one imported into the project with
  `asset_import`, whether or not a cue uses it;
- a cue's end is not after its start;
- two cues overlap when every operation of the batch is done;
- a cue id is not 1 to 64 of `a-z A-Z 0-9 - _`, or is in use;
- a cue named does not exist, or there is no caption track;
- the track is locked and the op is not `set_caption_track`. To replace or
  remove a locked track, unlock it first: a lock protects hand-corrected
  cues. The track `set_captions` gives carries its own `hidden` and `locked`;
- a style field is out of range;
- the track would hold more than 20,000 cues;
- the op changes nothing.

Every op is one undo step. A batch with several cue edits is one step.

### Several cues in one edit

Cues may overlap between two operations of one `edit_apply`, but not at the
end of it. So a cue can be made longer and the one after it moved out of the
way in either order:

```jsonc
"ops": [ { "op": "update_cue", "id": "c1", "end": 3 },
         { "op": "update_cue", "id": "c2", "start": 3, "end": 5 } ]
```

If two still overlap at the end, nothing of the batch is done, and the
refusal names both cues with their starts and ends. Each cue by itself must
be right after every operation, with its end after its start: to move one
past its old end, give `start` and `end` together. New in contract 0.50.0. An
older engine may answer `newer_format` for a project with a batch whose cues
overlapped on the way: it does when it has to go through that batch again.

**When the timeline changes**
Cues are on timeline time, not on clips. Moving, trimming or removing clips
leaves the cues where they are. `source` and `captions_stale` are how an app
notices that the audio under them changed.

## Reading

- `project_status` (full) includes `timeline.captions`.
- `timeline_diff` names a `captions` section when the track differs.
- `timeline_inspect` lists under `cues` each cue shown on a frame of the
  range (with `start`/`end`, or the whole timeline): its id, times and
  `first_frame .. end_frame`. A frame shows a cue when the frame's start is
  in the cue's `start .. end`. Its `warnings` name a cue shorter than a
  frame, which is never shown, and a cue that runs past the last clip:
  frames after the last clip are not drawn, so neither is that part of it.
- `render_compare` counts a frame whose cue changed as affected.

## Sidecar files

`captions_export` writes the track to a file next to a render:

```jsonc
{ "tool": "captions_export", "project": "film.toma", "output": "film.srt" }   // or .vtt
```

- SRT times round each start down and each end up to the millisecond, so a
  cue covers every one of its frames. Where that makes a cue end after the
  next one starts, its end is the next one's start, so touching cues still
  touch and never overlap. WebVTT does the same.
- Hidden tracks are written too. Styles are not; the report lists them as
  dropped.
- SRT text is written as it is. WebVTT escapes `&` as `&amp;` and `<` as
  `&lt;`, and writes `-->` in text as `--&gt;`.
- A track with no cues is refused with `invalid_request`, as is an output
  that does not end in `.srt` or `.vtt`. An existing file is replaced only
  with `overwrite`, and only when it is a subtitle file.
- `timeline_export` (OpenTimelineIO) notes the caption track as dropped and
  names the sidecar to use.

## Burned in (slice 1)

When the track is not hidden, `render_png`, `render_range` and every preview
draw each cue on the frames from its start to its end, above every clip and
layer. A cue's text is shaped like a text layer's: right-to-left and joined
scripts, and font fallback. Every character has a glyph, because the ops
refuse text that does not.
Lines break at `\n` and wrap at spaces to 90% of the canvas width; the
engine wraps, and a preview is what an export shows. Lines are 1.25 × `size`
apart. The block is centred horizontally. With `bottom` and `top` it sits 8%
of the canvas height from that edge; with `middle` it is centred.

The text is `color`, white by default. The outline is everything within
`outline_width` of a letter, so its corners are round. It lies behind the
letters of the whole cue: no letter gets thinner, and none is covered by the
outline of the next. It moves no text and changes no line break.

With `background: none` a shadow of the text and its outline, black at
50% opacity, softened by 6% of `size` and moved down by 4% of it, is drawn
under it. Where the outlines of two letters or lines meet, their shadow is
one, no darker than elsewhere. With `box` one rounded rectangle, black at 60% opacity, is drawn
behind all the lines. Its exact geometry, in canvas pixels, which a viewer
that draws captions itself should copy:

- `step` = 1.25 × `size`; the block of `n` lines is `n × step` tall, from
  `top` (8% of the canvas height from the top for `top`, `top` = height −
  8% of the height − block for `bottom`, centred for `middle`). Each line's
  baseline is at `top + i × step + 0.925 × size`.
- `widest` is the advance width of the widest line as shaped.
- The rectangle runs from `width/2 − widest/2 − 0.25 × size` to
  `width/2 + widest/2 + 0.25 × size` across, and from `top − 0.25 × size`
  to `top + block + 0.25 × size` down: 0.25 × `size` of padding on every
  side. An outline adds its width to that padding.
- Each corner is a quarter circle of radius 0.2 × `size` (never more than
  half the rectangle's shorter side), drawn as one cubic Bézier with handles
  of radius × 4(√2 − 1)/3 ≈ 0.5523 × radius. Filled with non-zero winding by
  exact area coverage, like every path.

Frames that show a cue are composited, and the frame cache keys each one by
its cue's text and resolved style, so editing one cue draws only its
frames again.

## Transcription (slice 2)

```jsonc
{ "tool": "transcribe_track", "project": "film.toma", "track": 0, "language": "en" }
// → { "words": [ { "text": "Welcome", "start": "1/2", "end": "9/10" }, … ],
//     "model": "parakeet-tdt-0.6b-v3", "language": "en", "no_speech": false,
//     "source": { "track": 0, "stamp": "…" } }
```

- It reads one audio track as the timeline plays it, with trims, gaps and
  levels resolved, and runs a local model. Nothing leaves the machine.
  `start`/`end` (optional) limit it to a range of the timeline.
- `language` is optional. Absent, Parakeet detects it; a language Parakeet
  lacks takes Whisper. `model` (optional) forces one of `speech_models`.
- Speech is found first with a voice detector (Silero VAD), and only those
  stretches are recognised, so silence never turns into text.
- Word times are timeline seconds. Each start and end is snapped to the
  nearest energy edge of the sound within 300 ms, because neither model is
  cut-accurate on its own (Parakeet's starts run about 150 ms early and it
  gives no ends). Words never overlap.
- `source` is the track and a stamp of what it played when the job started,
  for the app to pass on in `set_captions`.
- It edits nothing. An app or agent turns words into cues and sends
  `set_captions`.
- `notifications/progress` reports `preparing`, `loading`, `transcribing`
  and `finalizing`, and `notifications/cancelled` stops it.
- The model loads on demand and unloads after, and never runs alongside an
  export's or preview's GPU work: those wait, or it waits for them.

**Models**

Models are not in the engine. They are downloaded once, on request, into
the models folder, the first of:
- `TOMADA_MODELS`;
- `models` in `TOMADA_HOME`, so a run isolated with `TOMADA_HOME` keeps its
  own models;
- the per-user data folder: `%LOCALAPPDATA%\Tomada\models` on Windows,
  `~/Library/Application Support/Tomada/models` on macOS, and
  `$XDG_DATA_HOME/tomada/models` (default `~/.local/share/tomada/models`)
  on Linux.

On macOS and with `TOMADA_HOME` set, the models folder sits inside the folder of the session records; the names do not meet. On Windows and Linux it is not the folder of the session records
([engine-process.md](engine-process.md)): models are gigabytes of data that
can be downloaded again, so they go to the local data folder, which is not
copied between machines (`%APPDATA%` roams) or kept with settings. The app
and the server find the same folder by these rules. Nothing is downloaded
without a call that asks for it.

```jsonc
{ "tool": "speech_models" }
// → { "folder": "…", "models": [ {
//       "id": "parakeet-tdt-0.6b-v3", "languages": ["en", "de", …],
//       "bytes": 2550000000, "installed": false, "default": true,
//       "runs_on": ["cuda", "cpu"], "memory_bytes": 6000000000,
//       "licence": "CC-BY-4.0", "attribution": "Parakeet TDT 0.6B v3 by NVIDIA, CC BY 4.0" },
//     { "id": "whisper-large-v3-turbo", … } ] }
{ "tool": "speech_model_install", "model": "parakeet-tdt-0.6b-v3" }
// → progress as it downloads; every file checked by SHA-256; cancel keeps nothing.
{ "tool": "speech_model_remove", "model": "parakeet-tdt-0.6b-v3" }
```

- `transcribe_track` with a model that is not installed is refused with
  `not_found`, naming `speech_model_install`.
- The voice detector (2 MB) is installed with the first model.
- An app shows `attribution` wherever it shows the transcript.

*Open*: the files' download location (Hugging Face mirrors of the
published ONNX exports, pinned by commit and checksum) and whether
Parakeet runs fp16 or int8 once one is shown to work.
