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
{ "op": "set_caption_style", "cue": "c2", "reset": true }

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
- a cue would overlap another;
- a cue id is not 1 to 64 of `a-z A-Z 0-9 - _`, or is in use;
- a cue named does not exist, or there is no caption track;
- the track is locked and the op is not `set_caption_track`. To replace or
  remove a locked track, unlock it first: a lock protects hand-corrected
  cues. The track `set_captions` gives carries its own `hidden` and `locked`;
- a style field is out of range;
- the track would hold more than 20,000 cues;
- the op changes nothing.

Every op is one undo step. A batch with several cue edits is one step.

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

The text is white. With `background: none` a shadow of the text, black at
50% opacity, softened by 6% of `size` and moved down by 4% of it, is drawn
under it. With `box` a rectangle, black at 60% opacity, is drawn behind the
lines, padded by 0.25 × `size` on the left and right.

Frames that show a cue are composited, and the frame cache keys each one by
its cue's text and resolved style, so editing one cue draws only its
frames again.

## Transcription (slice 2)

```jsonc
{ "tool": "transcribe_track", "project": "film.toma", "track": 0, "language": "en" }
// → { "revision": 12, "words": [ { "text": "Welcome", "start": "1/2", "end": "9/10" }, … ],
//     "model": "parakeet-tdt-0.6b-v3", "device": "cpu", "language": "en",
//     "no_speech": false, "source": { "track": 0, "stamp": "…" },
//     "attribution": "Speech recognition by NVIDIA Parakeet TDT 0.6B v3, …" }
```

- It reads one audio track as the timeline plays it, with trims, gaps and
  levels resolved, and runs a local model. Nothing leaves the machine.
  `start`/`end` (optional) limit it to a range of the timeline, at most two
  hours long. A muted track plays silence, so it gives no words.
- Speech is found first with a voice detector (Silero VAD), and only those
  stretches are recognised, so silence never turns into text.
  `no_speech` is true when nothing was heard.
- Word times are timeline seconds. Each start and end is snapped to the
  nearest energy edge of the sound, because the model is not cut-accurate
  on its own: Parakeet's starts run about 150 ms early and it gives no ends.
  A start moves at most 300 ms and never past the word's own end or the
  next word's start; an end is the falling edge before the next word.
  Words never overlap.
- `language` is optional and is not detected: the answer gives back the
  one asked for, or none. Parakeet recognises the 25 languages it lists in
  `speech_models` whatever is asked; a language it does not list is
  refused with `invalid_request`.
- `model` (optional) forces one of `speech_models`. Without it the engine
  takes the model marked `default`: Parakeet on the CPU when the machine has
  8 GB of memory free. With less, and no model forced, the call is refused
  with `unsupported` until the smaller fallback model ships.
- `device` says where it ran. This slice runs on the CPU only.
- `source` is the track and a stamp of what it played when the job started,
  for the app to pass on in `set_captions`. `timeline_inspect` then reports
  `captions_stale`.
- It edits nothing. An app or agent turns words into cues and sends
  `set_captions`.
- `notifications/progress` reports `preparing`, `loading`, `transcribing`
  and `finalizing`, and `notifications/cancelled` stops it.
- The model loads for the call and unloads after. Loading Parakeet takes
  tens of seconds and about 3 GB of memory.
- An app shows `attribution` wherever it shows the transcript.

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
// → { "folder": "…", "free_memory_bytes": 9100000000, "free_disk_bytes": 80000000000,
//     "models": [ {
//       "id": "parakeet-tdt-0.6b-v3", "languages": ["bg", "cs", …],
//       "bytes": 2500000000, "installed": false, "default": true,
//       "runs_on": ["cpu"], "memory_bytes": 6000000000,
//       "licence": "CC-BY-4.0", "attribution": "Speech recognition by NVIDIA …" } ] }
{ "tool": "speech_model_install", "model": "parakeet-tdt-0.6b-v3" }
// → { "model": "…", "folder": "…", "downloaded_bytes": 2510000000 }
{ "tool": "speech_model_remove", "model": "parakeet-tdt-0.6b-v3" }
// → { "model": "…", "folder": "…" }
```

- Install downloads the model, the voice detector (2 MB) and the ONNX
  Runtime library (about 8 MB) the engine loads to run them. Files already
  in place are not downloaded again.
- Every file is pinned by URL, size and SHA-256: the model and the voice
  detector from Hugging Face at a fixed commit, the runtime from its GitHub
  release. Files download to a staging folder and move into place only
  when all of them pass, so a failed or cancelled install keeps nothing.
- Install is refused with `no_space` when the disk has less free than the
  download plus 10%. Install and remove are refused with `busy` while a
  transcription uses the model.
- Remove deletes the model. The voice detector and runtime stay, since
  other models use them.
- `transcribe_track` with a model that is not installed is refused with
  `not_found`, naming `speech_model_install`.
- Parakeet runs in full precision (fp32).

*Next*: a smaller multilingual fallback (Whisper large-v3 turbo, int8) for
machines without 8 GB free and for languages Parakeet lacks, and Parakeet
on NVIDIA GPUs.
