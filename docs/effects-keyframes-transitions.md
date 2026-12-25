# Effects, keyframes and transitions (contract preview)

**Status: implemented.** Effects (blur), keyframes and the dissolve are in
the engine. This page was written first, to fix the shapes so an app could be
built against a fake while the engine was written.
Blur shipped in contract 0.29.0, keyframes in 0.30.0 and the dissolve in
0.31.0. Their ops and fields are a format change: an older engine opening a
project that uses them answers `newer_format`.

Behaviour marked *open* may still change, and the change will be noted here.

Contract 0.38.0 adds the easings `back`, `spring` and `cubic_bezier`, and
the same keyframe operations on text and vector layers: see
[moving-graphics.md](moving-graphics.md).

## Where it lives in the state

Effects belong to a video clip, and keyframes to a clip. Transitions belong to the
timeline. `project_status` returns them inside the state it already returns.
`timeline_diff` reports them as follows:

- A clip whose effects or keyframes change is in `clips.changed`, whole, as
  any other clip change is.
- A change to any transition adds `"transitions"` to `sections`. Read
  `timeline.transitions` again whole.

```jsonc
// A clip, as project_status and timeline_diff return it (new fields only)
{
  "id": "product",
  "stream": "video",
  "transform": { "x": 0, "y": 0, "scale": 0.3, "rotation": 0, "opacity": 1 },
  "effects": [
    { "id": "fx1", "effect": "blur", "radius": 12 },
    { "id": "fx2", "effect": "blur", "radius": 4, "bypass": true }
  ],
  "keyframes": [
    { "property": "scale", "keys": [
      { "at": "1/5", "value": 0.3, "ease": "linear" },
      { "at": "21/5", "value": 0.38, "ease": "smooth" } ] },
    { "property": "effect", "effect": "fx1", "param": "radius", "keys": [
      { "at": "6/5", "value": 12, "ease": "linear" },
      { "at": "26/5", "value": 0, "ease": "ease_out" } ] },
    { "property": "position", "keys": [
      { "at": 0, "value": { "x": 0, "y": 0 }, "ease": "linear" },
      { "at": 2, "value": { "x": 120, "y": -40 }, "ease": "ease_in" } ] }
  ]
}

// The timeline (new field only)
{
  "transitions": [
    { "id": "tr1", "transition": "dissolve", "from": "street", "to": "interview-b",
      "before": "1/5", "after": "1/5" }
  ]
}
```

Both fields are left out when empty, as `gains` is. Times are exact, like
every time in the contract: an integer or a fraction string.

## Effects

`effects` is an ordered stack on a video clip. The first effect applies
first. The stack applies to the clip's picture after framing and before the
transform, so a blurred clip scales and moves with its blur. Each effect has
an id that is stable for its life. An id is unique within its clip.

| effect | parameters | range |
| --- | --- | --- |
| `blur` | `radius`: pixels | 0 to 100 |
| an effect file, by name (contract 0.39.0) | `params`: what its manifest lists | what its manifest says |

- **Radius:** counted in canvas pixels at the size the clip's framing gives
  (transform scale 1). A clip scaled to 30% shows its blur scaled by the
  same amount. Radius 0 changes nothing.
- **Blur kernel:** a Gaussian with σ = radius / 3, with edge pixels repeated
  past the picture's edge. Two blurs in one stack draw as one, with
  σ = √(σ₁² + σ₂²).
- **Bypass:** `bypass: true` keeps the effect, its values and its keyframes,
  and skips it when drawing. It is left out when false.

An effect file is stored with the hash of its exact version and the value of
every parameter:

```jsonc
{ "id": "fx3", "effect": "wash", "hash": "5f1c…", "params": { "amount": 0.25, "tint": "#ff8000" } }
```

The effect ops and the keys on an effect take `layer` in place of `clip` for a
text or vector layer. `add_effect` takes the version stored last, or the one whose hash is given as
`effect`, and fills in defaults. `update_effect` changes only the `params`
given, and with `effect` takes another version of the same file. See
[effect-files.md](effect-files.md).

Ops (inside `edit_apply`, like every op):

```jsonc
{ "op": "add_effect", "clip": "product", "effect": "blur", "radius": 12,
  "id": "fx1",        // optional; the engine assigns one when omitted
  "index": 0 }        // optional; place in the stack, default the end
{ "op": "update_effect", "clip": "product", "id": "fx1",
  "radius": 8, "bypass": true, "index": 1 }   // only the fields given change
{ "op": "remove_effect", "clip": "product", "id": "fx1" }   // also removes its keyframes
```

These ops are refused with `invalid_op` when any of the following holds:
- the clip is an audio clip;
- the effect name is unknown;
- a value is out of range;
- an id is already used, or does not exist;
- an index is past the end of the stack;
- the clip's blurs would add up to more than radius 192, counted as
  √(r₁² + r₂² + …) with bypassed ones included and each at the largest
  value it takes, static or keyed. That is σ 64, the widest blur drawn.

## Keyframes

A property with keys takes its value from them. The static value (the
transform field, or the effect's parameter) is not used while keys exist. It
comes back when the last key is removed.

Animatable properties, with the same units as their static form:

| `property` | value | static form |
| --- | --- | --- |
| `position` | `{ "x": px, "y": px }` from the canvas centre | `transform.x`, `transform.y` |
| `scale` | 1 = the framed size (0.38 is 38%) | `transform.scale` |
| `rotation` | degrees clockwise | `transform.rotation` |
| `opacity` | 0 to 1 | `transform.opacity` |
| `effect` + `effect` id + `param` | that parameter's value: a number (`radius`), or for an effect file also a point or `"#rrggbb"` | the effect's field or `params` |
| `gain` (audio clips only) | decibels, -120 to 24 | the clip's `gain_db`; see [audio.md](audio.md#a-level-that-moves-keys) |
| `mask` + `param` | see [masks.md](masks.md#keyframes) | the mask's field |

**Timing**
- `at` is seconds on the clip, from its first frame, like a gain's `offset`.
  A key stays on the same picture when the clip moves.
- When a clip's start is trimmed, its keys shift so that each stays on the
  same source frame.
- A key that ends up outside the clip is kept and still shapes the values
  inside it. It can still be changed, moved back into the clip or removed.

**Values between and around keys**
- Before the first key, the property holds the first key's value.
- After the last key, it holds the last key's value.
- Between two keys, `ease` on the later key shapes the change: it is the
  key's *incoming* easing. The first key's `ease` is stored and unused.
- The value at a frame is read at that frame's time.

Each easing curve gives the progress p from 0 to 1 over the segment:

| `ease` | curve |
| --- | --- |
| `linear` | p |
| `ease_in` | p² |
| `ease_out` | 1 − (1 − p)² |
| `smooth` | 3p² − 2p³ |
| `back` | past 1 by a tenth, then back to it |
| `spring` | swings past 1, short of it, and settles |
| `{ "cubic_bezier": [x1, y1, x2, y2] }` | the CSS curve of that name |
| `hold` | 0 all the way, and 1 at the key |

`hold` is a jump: the value of the key before stays until this key's time, and the frame there has this one's. One key does it, not two a frame apart. In a clip that `set_speed` turns to play backwards it is stored as `jump`, this key's value from the key before on, so the change stays on its picture.

`back`, `spring` and `cubic_bezier` are worked out in [moving-graphics.md](moving-graphics.md#easing).
A value that runs past the range of its property stops at the end of the range.

A new key's default is `linear`, in `set_keyframes` too.

Ops. `property` takes the same tagged form everywhere. An effect parameter
is written `"property": "effect", "effect": "fx1", "param": "radius"`.

```jsonc
// Adds a key at `at`, or changes the key already there. Only the fields given
// change; a new key needs `value`.
{ "op": "set_keyframe", "clip": "product", "property": "scale",
  "at": 4, "value": 0.38, "ease": "smooth" }
// Retimes a key and keeps its value and easing. Refused when `to` already has a key.
{ "op": "move_keyframe", "clip": "product", "property": "scale", "from": 4, "to": "59/15" }
{ "op": "remove_keyframe", "clip": "product", "property": "scale", "at": 4 }
// Removes every key of one property, for "Replace N keyframes?".
{ "op": "clear_keyframes", "clip": "product", "property": "scale" }
// Replaces every key of one property at once; [] clears it. Keys may be
// anywhere here, also outside the clip, as status shows them.
{ "op": "set_keyframes", "clip": "product", "property": "scale", "keys": [
  { "at": "1/5", "value": 0.30, "ease": "linear" }, { "at": "21/5", "value": 0.38, "ease": "smooth" } ] }
```

Keyframe ops are refused with `invalid_op` when any of the following holds:
- the clip is an audio clip;
- the property names an effect id the clip does not have, or a parameter
  that effect does not have;
- `set_keyframe` makes a new key outside `0 ≤ at ≤ duration`. Changing a key
  that is already there is allowed wherever that key is;
- `move_keyframe` has `to` outside `0 ≤ to ≤ duration`, or `to` already has
  a key;
- a key time asked for (a new key, a move target, every key of
  `set_keyframes`) is more than 1,000,000 s from
  the clip's start either way, or is a fraction whose denominator is over
  1,000,000;
- the value has the wrong form. `position` takes `{ "x", "y" }` and every
  other property takes a number;
- the value is outside the range the property's static form accepts. Those
  are the ranges of `set_transform` and of the effect's parameters (opacity 0
  to 1, radius 0 to 100). A value out of range is refused, not clamped;
- `move_keyframe` or `remove_keyframe` finds no key at `from` or `at`, or
  `clear_keyframes` finds a property with no keys.

Like every refused op, these answer `invalid_op`, and so does an effect op
naming a clip or an effect id that does not exist.

**Undo**
- One `edit_apply` is one undo entry.
- During a drag, show the moved key locally and send one `move_keyframe`
  when the drag ends.
- A cancelled preview sends nothing.

### Zoom to a point

`set_transform` with `zoom` (contract 0.60.0) works the keys out from what is seen in a frame:

```jsonc
{ "op": "set_transform", "clip": "talk", "zoom": {
    "x": 1430, "y": 380,     // canvas pixels from the top left, as in the frame at start
    "by": 2,                 // twice as large as in that frame
    "start": 4, "end": 5,    // timeline seconds, on the clip
    "ease": "smooth" } }     // optional; this is the default
```

- **A box** in place of the point: `"box": { "x0": 1200, "y0": 250, "x1": 1660, "y1": 510 }`. Its middle is the point. Without `by` the picture gets as large as the box still fits the frame.
- **Where the point ends:** in the middle, or as near as it comes before the picture's edge would show. The reply says where when it isn't the middle. A picture too small to fill the frame isn't cut off more than needed.
- **What it takes into account:** the clip's framing, transform, keys and speed, a mask that crops it (by the box round what it paints), and the keys of the groups it is in.
- **What is stored** is a `set_keyframes` for `position` and one for `scale`. Keys between `start` and `end` make way, the others stay. A later key still counts: the picture goes there after the zoom, or jumps there at a `hold` key, and the reply says so.
- **Out again:** a second zoom with `by` 0.5 after one of 2. A picture that just filled the frame before ends as it was.
- **Refused:** a point that isn't on the clip's picture in that frame, times outside the clip, a start inside a curved move, whose curve would change, and a zoom on a turned picture that would take the point out of the frame.

A picture you look at in a reply is often smaller than the canvas. Count in canvas pixels.

### A picture that no longer fills the frame

When keys move a clip that filled the frame so that black shows beside it, `edit_apply` says so in `notes`: which clip, from when, and how much of the frame is bare at worst. It is worked out without drawing. Nothing is said when the clip never filled the frame before that, as one that comes in from outside or grows to full size, or when it is see-through or cropped by a mask.

What other clips and vector layers hide is taken off, each where it lies and while it is at least half opaque. Of a layer the eight largest filled shapes count, and only those without a hole or a dent: with others the note can say more than is bare. What an effect or a transition does to the picture's edge isn't seen. A cut, a trim or a move of the clip doesn't tell it again. When an edit adds a second place where black shows, only that one is told.

### Motion presets

Presets are not engine ops. A preset is a set of keyframe ops in one
`edit_apply`, so it is one undo entry, and the app or the agent chooses its
numbers. The worked Zoom in example on a clip from 11.8 s to 17.8 s is:

```jsonc
// The edit_apply call's arguments
{ "project": "promo.toma", "expected_revision": 41, "ops": [
  { "op": "clear_keyframes", "clip": "product", "property": "scale" },   // only after "Replace"
  { "op": "set_keyframe", "clip": "product", "property": "scale", "at": "1/5",  "value": 0.30 },
  { "op": "set_keyframe", "clip": "product", "property": "scale", "at": "21/5", "value": 0.38, "ease": "smooth" } ] }
```

Other properties are untouched.

## Transitions

A transition sits on a cut. A cut is two clips on the same video track where
the first ends exactly where the second starts. `from` is the clip before
the cut and `to` the clip after it.

The transition runs over `cut − before … cut + after`. The cut and both
clips' timing stay fixed. Sound is unchanged: a transition is video only.

`dissolve` is described here. `block_wipe` and transitions of your own are
effect files that run over the same time: see
[effect files](effect-files.md#transitions). At output time t, a dissolve is
`to` drawn over `from` with opacity w, where:

```
w = clamp((t − (cut − before)) / (before + after), 0, 1)
```

Each clip keeps its own effects, keyframes and transform.

To show past the cut:
- `from` uses its source after its out point.
- `to` uses its source before its in point.

Where the source has no frames there, the clip holds its last frame
(`from`) or first frame (`to`) (*open*: this may become a refusal or a
status note).

```jsonc
{ "op": "add_transition", "transition": "dissolve", "from": "street", "to": "interview-b",
  "before": "1/5", "after": "1/5", "id": "tr1" }      // id optional
{ "op": "update_transition", "id": "tr1", "before": "3/10" }   // only the fields given change
{ "op": "remove_transition", "id": "tr1" }
```

The example above is 6 frames on each side of the cut at 30 fps. Dragging
the start 3 frames earlier is
`{ "op": "update_transition", "id": "tr1", "before": "3/10" }`, which makes
9 before and 6 after.

These ops are refused when any of the following holds:
- the clips are not on one video track with no gap between them;
- either side is negative, or both are 0;
- `before` is longer than `from`, or `after` is longer than `to`;
- the transition would overlap another transition on the same clip. A clip
  between two transitions must hold the `after` of the one into it plus the
  `before` of the one out of it;
- the cut already has a transition.

**When an edit separates the clips**
- An edit that moves, trims, splits or removes either clip so that they no
  longer meet removes the transition in the same commit, with a note in the
  commit's `notes`.
- A side that no longer fits its clip is shortened to fit, also with a note.
  Two transitions that would then overlap on one clip are both shortened,
  in proportion to their sides, so that they meet.
- Each op of a batch is followed on its own. A batch that separates two
  clips and then closes the gap again removes their transition; add it
  again at the end of the same batch.

## Not in this version

The following are not part of this version:
- other transitions in the catalogue;
- the other looks (Warm, Cool, …);
- keyframes on captions;
- automatic audio crossfades;
- crop, speed and grading.

## Motion blur

```json
{ "op": "set_shutter", "clip": "car", "shutter": 180 }
{ "op": "set_shutter", "layer": "title", "shutter": 180 }
{ "op": "set_shutter", "group": "logo", "shutter": 180 }
```

A thing its keys move is spread along its way, as a camera would have caught it. `shutter` says how long the shutter is open, in degrees of the time a frame lasts: 180, half of it, is what film cameras have; 360 is the most, 0 is off, which everything is until it is set.

- **Direction and strength come from the keys** of `position`, `scale` and `rotation`: what moves faster blurs more, along its curve. Those of the groups it is in count too.
- **A jump stays a jump.** Two keys no more than a frame apart, between which a thing goes more than four times as fast as before and after, are a cut: neither side of it blurs into the other. Keys on every frame of one movement blur as that movement.
- **What stands still** is drawn exactly as without it, and so is what moves less than half a pixel while the shutter is open.
- **It stays in place.** The shutter is open as long before the frame's time as after it.
- **A group with a shutter that its own keys move blurs as one picture:** clips, layers and all, as if it were one photo of the group. Its captions stay where they are and sharp. Where a layer or clip outside the group is drawn between two things in it, what is under it and what is over it blur each by itself, along the same way.
- **Inside such a group,** things that keys of their own move are blurred along that way first, by their own `shutter` or, without one, the group's. Their own `shutter` says nothing about how the group blurs.
- **In a group without a shutter,** a clip or layer that has one is blurred along all that moves it, the keys of the group among it.
- **The picture inside a clip** is not blurred by what moves in it, and neither is what `set_motion` moves inside a layer, such as letters that come in one by one. The `blur` of `set_motion` is softness, the same to all sides; a layer can have both, the softness first.

A frame is the mean of what the thing is at up to 64 moments, about one for each pixel it goes. Live preview and export draw it the same.
