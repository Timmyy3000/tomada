# Captions (contract preview)

**Status: slice 1 shipped in contract 0.35.0, slice 2 in 0.53.0, slice 3 in 0.57.0.** This page fixes the shapes of captions so an app and an agent can
be built against them while the engine is written. It ships in three slices:
1. the caption track, its ops, captions burned into rendered frames, and
   sidecar files (`.srt`, `.vtt`);
2. `transcribe`, local speech recognition, with progress and cancel ([speech](speech.md));
3. `captions_make`, cues from transcribed words (below).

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
| `position` | `bottom`, `middle`, `top`, or `{ "x", "y" }`: its centre in canvas pixels, moved so far that it stays 5% from every edge with its box and outline, as far as it fits | `bottom` |
| `background` | `none` (text with a shadow) or `box` (a contrast backing) | `none` |
| `color` | `#rrggbb`: the letters | `#ffffff` |
| `outline_color` | `#rrggbb`: the outline | `#000000` |
| `outline_width` | pixels at the canvas size, 0 to 200: how far the outline reaches past the letters. 0 is no outline | 0 |
| `look` | `none`, `color`, `box`, `pop`: how the word that is spoken shows, see [below](#the-spoken-word) | none |
| `highlight` | `#rrggbb`: the spoken word, or the box behind it | `#ffd60a`; with `pop` the colour of the letters |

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

## The spoken word

New in contract 0.72.0, with a free `position`.

```jsonc
{ "op": "set_caption_style", "look": "box", "highlight": "#ffd60a" }                       // a box behind the word that is spoken
{ "op": "set_caption_style", "look": "pop", "size": 150, "position": { "x": 960, "y": 800 } } // words come one by one, anywhere
{ "op": "set_caption_style", "cue": "c4", "look": "none" }                                  // this one without; null: as the track has it
```

- `color` draws the spoken word in `highlight`. `box` puts a rounded box of it behind the word, whose letters are black or white, whichever reads better. With `pop` each word comes when it is spoken, a little too large at first, in 0.2 s; with a `highlight` the newest has that colour.
- A word is the spoken one until the next begins. The cue is laid out once, whole, so no other word moves. Big words two or three at a time are `pop`, a large `size` and `captions_make` with `words` 3.
- **`words` in a cue** says when each of its words is spoken, in seconds from the cue's start, one time for each word between white space: `"words": ["0", "1/5", "13/25"]`. `captions_make` always stores them, so a look can come later. `add_cue`, `update_cue` and `set_captions` take them too: whoever splits a cue gives each half its own.
- **Where a cue has none**, written by hand or from a subtitle file, the words share its time by their length. That is a guess and can be a few tenths of a second off; `notes` says for how many cues it is so. `captions_make` with `replace` gives them the times of the speech.
- **A cue that changes:** moved as it is, its words go along. With an edge trimmed they stay on the speech; what is spoken after its end then never shows, and `notes` says so. With both edges moved the same way and another length, they take their share of it. A track sent whole without `words` keeps those of the cues it still has, when their text begins or ends as before. With other words, those at the front and the back that are the same keep their times, and what is new between them shares the time there; as many words as before keep all times. Time taken out of the film moves them with the rest.
- A project with `look`, `highlight`, `words` or a free `position` answers `newer_format` in an older engine. Subtitle files have none of it.
- Not yet: in a line that mixes writing directions the box of a word that is torn apart lies behind what is between, and letters of two words joined into one sign count as the first.

The geometry, for a viewer that draws captions itself, with `size` as s: the box goes from the word's advance box 0.12 s out on both sides, from 0.86 s above its baseline to 0.30 s below, corners 0.16 s; the word on it has no outline, and the box casts the shadow. A word that pops in is scaled about its middle, 0.35 s above the baseline, by 0.5 + 0.5·(1 + 3.2u³ + 2.2u²) with u = age / 0.2 − 1, and fades in over 0.08 s; its age counts the frame it comes on.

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
  at its start or end, a control character or line break other than `\n`, a start
  before 0, or a start or end after 1,000,000 s or with a denominator over
  1,000,000;
- a cue's text has a character that none of its fonts has, or a letter with a mark, such as an accent, that no single font has both of. Special spaces, such as the narrow one before a French exclamation mark, need none: they are drawn from the font's plain space. The fonts are the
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
Lines break at `\n` and wrap at spaces to 90% of the canvas width, or after
512 characters. A stretch of more than 512 characters without a space is
broken to that width too: where its script allows it, such as between Chinese
characters, and otherwise between any two letters. The engine wraps, and a
preview is what an export shows. Lines are 1.25 × `size` apart. The block is
centred horizontally. With `bottom` and `top` it sits 8% of the canvas height
from that edge; with `middle` it is centred.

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

## Captions from speech

```json
{ "project": "film.toma", "expected_revision": 12 }
{ "project": "film.toma", "expected_revision": 12, "clip": "talk", "words": 3, "replace": true }
```

`captions_make` turns words that [`transcribe`](speech.md) found into cues, in one edit that one undo takes back. Without more it takes every clip that is heard; `clip` takes one, `start` and `end` a stretch of the timeline, in seconds.

- **Cues** have at most two lines. They end where a sentence does, or else at a comma, a pause or before the next part of the sentence, and stay for a second at least where there is room. A line has up to 38 characters, or `line`, and never more than fit the canvas in the caption style there is: set the style first.
- **`words`** shows at most so many at a time, 1 to 10, in one line, each until the next. For vertical video, 2 or 3.
- **What is there stays.** Nothing is put over a cue there is, and the words said under it are left out. With `replace: true` the cues whose middle lies in the stretch are taken out and made anew.
- **After a cut, a move or a change of speed** cues stay where they were. Make them again for that stretch with `replace: true`. A word somebody corrected in a cue is corrected in the new one too, where it is heard beside one of the same words again. Texts that were changed more than that are listed in `lost`.
- **Groups.** A cue goes into the group of the clip that says it, and stays within that group's clips.
- **Fillers and broken-off words are left out.** Repeats stay: some are meant.
- A clip that plays backwards gets none.

The reply has the new cues, and in `check` the words the model was less than 70 % sure of, the least sure first: `[word, start in ms, percent, cue]`. A name can be wrong with a high number too. Have the person who knows the names read the captions, and correct them with `update_cue`. When people talk at the same time their words come mixed, and nobody hears that from the text: listen there.
