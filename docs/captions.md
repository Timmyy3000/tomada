# Captions (contract preview)

**Status: preview.** This page fixes the shapes of captions so an app and an
agent can be built against them while the engine is written. It ships in
three slices:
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
- `text` is what is shown. It may hold line breaks (`\n`).
- `heard` is what recognition produced, kept apart from corrections. It is
  absent for typed or imported cues. The engine stores it and never shows it.
- `style` holds this cue's own style fields, over the track's. Absent: the
  track's style.

**Style**

| Field | Values | Default |
|---|---|---|
| `font` | an imported font's media hash | the engine's bundled DM Sans (*open*: slice 2) |
| `weight` | 400, 500, 600, 700 | 600 |
| `size` | pixels at the canvas size, 8 to 400 | 72 |
| `position` | `bottom`, `middle`, `top` | `bottom` |
| `background` | `none` (text with a shadow) or `box` (a contrast backing) | `none` |

**Track**
- `hidden` keeps the cues and leaves them out of renders. Sidecar files still
  hold them.
- `locked` refuses every cue edit, every style edit and `set_captions` until
  it is unlocked. `set_caption_track` always works, for the eye and the lock.
- `source` names the audio track a transcription came from, and a stamp of
  what that track played then. The engine stores it; `timeline_inspect`
  reports `captions_stale: true` when the track now plays something else
  (*open*: the stamp is the engine's, so the app compares it rather than
  computing its own).

## Ops

```jsonc
// The whole track at once: an import, a transcription, or null to remove it.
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
- a cue has no text (only spaces counts as none), more than 1000 characters,
  or a start before 0;
- a cue's text has a character that none of its fonts has. The fonts are the
  cue's `font`, then the track's, then the bundled DM Sans, then the
  engine's bundled fallbacks (*open*: which scripts they cover). The message
  names the character, as for `add_text`. A style change that changes a font
  checks every cue it reaches;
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

- `project_status` (full) and `timeline_inspect` include `timeline.captions`.
- `timeline_diff` names a `captions` section when the track differs.
- `timeline_inspect` with `start`/`end` lists the cues that overlap the range.

## Sidecar files

`captions_export` writes the track to a file next to a render:

```jsonc
{ "tool": "captions_export", "project": "film.toma", "output": "film.srt" }   // or .vtt
```

- SRT times round each start down and each end up to the millisecond, so a
  cue covers every one of its frames. Where that makes a cue end after the
  next one starts, its end is the next one's start, so touching cues still
  touch and never overlap. WebVTT does the same.
- Hidden tracks are written too. Styles are not.
- `timeline_export` (OpenTimelineIO) notes the caption track as dropped and
  names the sidecar to use.

## Burned in (slice 2)

When the track is not hidden, `render_png`, `render_range` and every preview
draw each cue on the frames from its start to its end, above every clip and
layer. A cue's text is shaped like a text layer's: right-to-left and joined
scripts, and font fallback. Every character has a glyph, because the ops
refuse text that does not.
Lines break at `\n` and wrap to 90% of the canvas width. The block is centred
horizontally. With `bottom` and `top` it sits 8% of the canvas height from
that edge; with `middle` it is centred.

*Open*: the shadow's and the box's exact look, and whether wrapping is the
engine's or only the app's.

## Transcription (slice 3)

```jsonc
{ "tool": "transcribe_track", "project": "film.toma", "track": 0, "language": "en" }
// → { "words": [ { "text": "Welcome", "start": "1/2", "end": "9/10" }, … ],
//     "model": "parakeet-tdt-0.6b-v3", "no_speech": false }
```

- It reads one audio track as the timeline plays it, with trims, gaps and
  levels resolved, and runs a local model. Nothing leaves the machine.
- Word times are timeline seconds. They are snapped to the energy edges of
  the sound, because neither candidate model is cut-accurate on its own.
- It edits nothing. An app or agent turns words into cues and sends
  `set_captions`.
- `notifications/progress` reports `preparing`, `loading`, `transcribing`
  and `finalizing`, and `notifications/cancelled` stops it.
- The model loads on demand and unloads after, and never runs alongside an
  export's or preview's GPU work.

*Open*: how the model is installed and where it lives.
