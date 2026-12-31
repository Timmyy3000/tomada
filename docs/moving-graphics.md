# Moving graphics and text

A text layer or a vector layer can be on screen for part of the timeline, and it can slide, grow, turn and fade as a whole. It uses the keyframes video clips use: the same operations, the same rules, the same easings. Name a `layer` where you would name a `clip`.

What happens inside a layer, such as letters that arrive one by one or a stroke that draws itself, is its [motion](motion.md). Both work together.

## A card that slides in, overshoots and settles

One `edit_apply` adds the card where it should end up, says when it is there, and brings it in from the left:

```json
{ "project": "promo.toma", "expected_revision": 7, "ops": [
  { "op": "add_vector", "id": "card", "svg": "<hash>", "x": 640, "y": 300, "start": 2, "duration": 5 },
  { "op": "set_keyframes", "layer": "card", "property": "position", "keys": [
    { "at": 0,     "value": { "x": -700, "y": 300 }, "ease": "linear" },
    { "at": "4/5", "value": { "x": 640,  "y": 300 }, "ease": "spring" } ] },
  { "op": "set_keyframes", "layer": "card", "property": "opacity", "keys": [
    { "at": 0, "value": 0, "ease": "linear" }, { "at": "1/5", "value": 1, "ease": "linear" } ] } ] }
```

- Place the layer where it should come to rest. Its position keys are in the same units as its `x` and `y`, so the last key repeats them. They are not steps from there: a shape drawn from a `path` has its top left corner as `x` and `y`, which the reply of `add_vector` gives. When no key is at the layer's place, the reply's `notes` say how far the first one is from it.
- `ease` belongs to the key the value is moving into. The first key's is stored and unused.
- `layer_inspect` with `frame` returns `pose`: the position, scale, rotation and opacity at that frame, and where the ink lands.

Other moves are the same operation with other properties. An icon that turns while it fades:

```json
{ "op": "set_keyframes", "layer": "icon", "property": "rotation", "keys": [
  { "at": 0, "value": 0, "ease": "linear" }, { "at": 1, "value": 180, "ease": "smooth" } ] },
{ "op": "set_keyframes", "layer": "icon", "property": "opacity", "keys": [
  { "at": 0, "value": 1, "ease": "linear" }, { "at": 1, "value": 0, "ease": "linear" } ] }
```

A counter that ticks from 001 to 003 is three text layers in one place, one after the other: `"start": 1, "duration": "1/2"`, then `"start": "3/2"`, then `"start": 2`.

## Time on screen

`add_text` and `add_vector` take `start` and `duration`, in exact timeline seconds. `set_layer` changes them later, and `"duration": null` keeps the layer to the end of the timeline.

- A layer without either is there for the whole timeline, as before.
- It is on screen for output frames `ceil(start × rate) .. ceil((start + duration) × rate)`, the rule clips follow.
- Key times, and the clock of its motion, count from the moment the layer appears. Changing `start` moves everything the layer does.
- A layer has one time on screen. A motion can still carry `start` and `duration`, and the layer then follows those. `set_layer` with `start` or `duration` makes that time the layer's own; from then on the motion's clock is the layer's. A motion given with a `start` all the same begins that long after the layer appears, a `start` that is the layer's own changes nothing, and a `duration` of its own is left out; `notes` in the reply say which it was.
- The timeline ends with its last clip or its last layer that has a duration of its own, whichever is later. Only a sound that goes on for less than a frame after them makes it no longer. A film can be graphics alone. A layer without a duration, or with one only in its motion, does not make the timeline longer.

## Following a point

`follow` in `set_layer` makes a layer stick to a point of a clip's picture (contract 0.63.0):

```json
{ "op": "set_layer", "layer": "label", "follow": { "clip": "train", "x": 910, "y": 420, "at": 3 } }
```

- `x` and `y` are canvas pixels from the top left, as in the frame at `at`, in timeline seconds. The layer keeps the distance to the point that it has there, so place it first, in an edit before. `follow` goes in an edit of its own.
- **Take a point with something to go by:** a corner, an edge, a pattern, writing. What is followed is the piece of picture round it, about 40 pixels where the picture is 960 wide. A larger video is looked at in that size, so in one 1920 wide the place is right to about a pixel. Of something smaller than that piece, what lies behind it counts too, and can hold the point back. A plain place is refused. On a pattern that repeats evenly, such as a fence or stripes, it can jump to the next one: take a point beside it.
- **Several things, or a clip:** put them in a group and give `follow` to `set_group`, with the same fields. All of it moves as one and is measured once. The keys go on the group's `position`; a video that is to follow another goes in a group of its own: `group_range` with `clips`, then `set_group` with `follow` in the next edit. The clip with the point stays outside, and nothing in the group may follow a point by itself. Captions stay where they are. A group that also has `scale` or `rotation` keys needs its `anchor` on the thing, or it grows away from the point.
- **It is measured once,** on the processor, for the time both are on screen, and stored as `position` keys, as few as keep within a third of a pixel. Preview and export draw them like any keys, they can be corrected by hand, and one undo takes them back. `follow` in the state says what they were measured from.
- **The note in the reply says** from when to when it held, when the point was lost, from where on the layer stands still, and how far it is sure of that: past it, the place no longer looks as it did at first, so look at frames there. Things that turn, change shape or go behind others are lost sooner.
- **It does not follow the edit.** When the clip is later moved, trimmed, sped up or framed anew, or the layer's own `start` changes, the keys stay as they are. Then take them off with `clear_keyframes`, or of a group with `set_group` and `position` without keys, put the layer where it belongs in one frame, and send `follow` again. With keys still there, it keeps the distance they give it at `at`.
- The place is followed, not the turn or the size.
- At most 3600 frames of the video.

## How it lies on what is below

`blend` in `set_layer` says how a text or vector layer and the picture below it come together, once the layer is drawn whole, with its effects and its opacity (contract 0.63.0):

| `blend` | |
| --- | --- |
| `normal` | It covers what is below. The default. |
| `add` | Its light is added: sparks, fire, glow. Black is nothing. |
| `screen` | Added without ever passing white: softer, for haze and light over a bright picture. |
| `multiply` | It darkens what is below, as ink does: shadows, paper, stains. White is nothing. |

It works on the colours as they are stored, as in other editors. In a group with an effect, a layer blends with what is below it in that group, and not with the film under the group: `multiply` over an empty part of it shows nothing. So does one in a group with a `shutter`, while keys move the group. When a group with a blended layer fades, each thing in it fades by itself, and goes on blending with the film. Clips and groups have no blend of their own yet.

## Between the clips

Text and vector layers are drawn over every clip. `below_track` puts one lower: below the clips on that video track and every track above it, and over the clips on the tracks under it. Large words over the background and behind a clip:

```json
{ "op": "add_text", "id": "words", "text": "BEHIND", "font": "<hash>", "size_px": 400, "x": 960, "y": 680, "align": "center", "below_track": 1 }
```

With the background clip on track 0 and the other clip on track 1, the order is background, words, clip. `set_layer` changes it, and `"below_track": null` puts the layer back over everything.

- A clip that fills the canvas hides what is below it, layers too. Give it a transform, or frame it `fit`, to let them show round it.
- Layers in one place keep their paint order. Whatever makes a layer takes `index`, its place in that order from 0, the lowest: `add_text`, `add_vector` with a file, a path or a generator, `set_scene`, and `set_plot` for all of a graph. Left out, a new layer is on top. `set_plot` makes the layers of its graph anew each time, also when only `index` is given: what was changed on them by hand goes.
- `set_layer` with `index` moves a layer that is there, and the others keep their order: `{ "op": "set_layer", "layer": "title", "index": 0 }` puts it under all of them. `project_status` lists the layers in this order. An engine older than contract 0.91.0 answers `newer_format` to a project where this was used. Captions are over everything.
- `move_track` takes the layer along: it stays below the track it was put below. Moving a clip to another track does not.
- `timeline_inspect` lists the drawing order as `order`, runs of frames with their clips and layers, lowest first. `layer_inspect` with `frame` gives the order in that frame. A layer that is missing there is off screen or hidden behind a clip that fills the canvas.

## Keyframes on a layer

`set_keyframe`, `move_keyframe`, `remove_keyframe`, `clear_keyframes` and `set_keyframes` work as they do [on a clip](effects-keyframes-transitions.md#keyframes). What the values mean:

| `property` | value | while it has keys |
| --- | --- | --- |
| `position` | `{ "x", "y" }`, within ±1,000,000: where the layer's own `x` and `y` would put it | `x` and `y` are not used |
| `scale` | 0 to 100, or `{ "x", "y" }` for each direction. 1 is the size the layer is placed at | |
| `rotation` | degrees clockwise, within ±36,000 | |
| `opacity` | 0 to 1 | the layer's `opacity` is not used |
| `color` | `"#rrggbb"`, of a text layer | its `color` is not used |
| `fill`, `stroke` | `"#rrggbb"`, of a vector layer | everything filled, or every stroke, takes this colour |

- For a vector layer, `scale` 1 is its own `scale`, not one pixel per viewBox unit.
- For a fixed rotation or stretch, give the property one key.
- A new or moved key must be from 0 to the layer's duration, when it has one. A key left outside by a later change of duration is kept.
- `effect` sets a value of an effect on the layer, as on a clip: see [effect files](effect-files.md#on-words-and-graphics). The motion has a blur channel of its own.
- Outlines are drawn again at every size, so a small layer scaled up stays sharp.
- A layer holds at most 131,072 keys, 16,384 for one property. More than a few hundred are quicker [out of a table](#keys-out-of-a-table). Titles (`add_title`) take no time and no keys; use `add_text`.

### Keys out of a table

Movement that something else worked out, such as motion capture or a script, comes in a `.csv` file from the project's folder:

```
frame,x,y,arm.rotation,hand.x,hand.y
0,640,360,0,0,0
1,642,360,3.5,0,-1
2,645,361,7.25,,
```

```json
{ "op": "load_keys", "layer": "figure", "file": "walk.csv", "fps": 24 }
```

- **The first column** is `frame`, with `fps` for how many make a second, or `time`, in seconds with decimals, to a millionth. Both count from when the layer appears; `start` is added to them, and a `time` with it is rounded to a millionth again. Each row is later than the one before.
- **The other columns** are the layer's own `x`, `y`, `scale`, `rotation` and `opacity`; the same and `trim` of [a part of an SVG](figures.md), with its name in front, such as `arm.rotation`; or a value of [a 3D scene](scenes.md), such as `ball.at.x`, `ball.turn.y`, `ball.scale`, `light.turn`, `camera.eye.z` or `camera.fov`; colours are none. `x` and `y`, or `x`, `y` and `z`, go together. What the values mean is as above.
- **An empty cell** is no key there: the value runs straight from the one before to the one after. All keys are `linear`.
- It comes to one `set_keyframes` for each property and replaces the keys that were there. The project keeps the keys and not the file. One undo takes all of it back.
- A file has at most 8 MB, 1,024 columns and 16,384 rows, and the files of one edit 32 MB together. One that does not fit is refused as a whole, with the line and the column and never with what stands there.
- A reply writes out 400 keys. Of a lane beyond them it says how many there are, `"keys": "1440 keys"`; `project_status` with `detail` `full` has them all.

### Colour

```json
[
  { "op": "set_keyframes", "layer": "title", "property": "color", "keys": [{ "at": 0, "value": "#ffffff" }, { "at": 1, "value": "#ff8800", "ease": "smooth" }] },
  { "op": "set_keyframes", "layer": "logo", "part": "leaf", "property": "fill", "keys": [{ "at": 0, "value": "#208040" }, { "at": 2, "value": "#c04020" }] }
]
```

- With `part`, an element of the SVG with an `id`, only that part and what is inside it changes. Of several keys the ones nearest to a path count: its own, those of a group round it, those of the whole layer.
- A gradient gives way to the colour while there are keys. A path without a fill has none to key, and the edit says so.
- Between two keys the colour goes straight through [OKLab](https://bottosson.github.io/posts/oklab/), where equal steps look equal, so the middle is neither dark nor washed out. Colours of effects and of 3D scenes go through sRGB, as before.
- Easings, `hold` and moments work as for every other key. One that runs past its key stops at the strongest colour there is.
- A project with such keys answers `newer_format` in an engine older than contract 0.86.0.

### The anchor

A layer scales and turns about its anchor, which is its middle unless `set_layer` moves it. An anchor is given in fractions of the layer's `line_box`, which `layer_inspect` reports: the viewBox of a vector layer, the line from its ascender to its descender for text.

```json
{ "op": "set_layer", "layer": "bar", "anchor": { "x": 0, "y": 0.5 } }
```

With this, `scale` keys from `{ "x": 0, "y": 1 }` to 1 grow a bar out of its left end. `{ "x": 0, "y": 0 }` is the top left corner; values outside 0 to 1 lie outside the layer. The anchor moves with the layer.

## A part that fades to black as one

Several clips, titles and logos that fade together show through each other when each has its own opacity keys. When what they fade to is black, lay a black shape over all of them and let it come up instead:

```json
[
  { "op": "add_vector", "id": "to-black", "path": "M0 0H1920V1080H0Z", "fill": "#000000", "x": 0, "y": 0, "start": 57, "duration": 1 },
  { "op": "set_keyframes", "layer": "to-black", "property": "opacity", "keys": [{ "at": 0, "value": 0 }, { "at": "9/10", "value": 1 }] },
  { "op": "set_fade", "clip": "voice", "fade_out": 1 },
  { "op": "set_fade", "clip": "music", "fade_out": 1 }
]
```

The path is as large as the canvas. The last key comes a little before the shape ends, so that the last frame is all black. A sound has its own fade. Captions lie over everything, so they stay as they are: end them before the fade. To fade in from black, turn the values round and use `fade_in`.

## Easing

| `ease` | from 0 to 1 over the progress p |
| --- | --- |
| `linear`, `ease_in`, `ease_out`, `smooth` | p, p², 1 − (1 − p)², 3p² − 2p³ |
| `back` | past the value by a tenth, then back to it: 1 − (1 − p)²·(2.70158·(1 − p) − 1.70158) |
| `spring` | past it by about a sixth a quarter of the way in, short of it, and settled for the last quarter |
| `{ "cubic_bezier": [x1, y1, x2, y2] }` | the curve CSS calls `cubic-bezier`. x1 and x2 are 0 to 1, y1 and y2 −10 to 10 |
| `hold` | nothing until the key's time, then all of it at once |

They work on clips too. A value that runs past what its property can be stops there: opacity at 0 and 1, scale at its limits, a clip's blur radius at 0 and 100.

`spring` is 1 − d·(cos 4πp + (7 / 4π)·sin 4πp), where d falls from 1 to 0 as (e^(−7p) − e^(−7)) / (1 − e^(−7)). For a softer or harder overshoot use a `cubic_bezier` with y1 or y2 past 1: `[0.34, 1.2, 0.64, 1]` is a gentle one.

## The order

For every frame, in this order:

1. The layer's motion, where the layer rests: tracking, squash, depth and camera of a text layer, `trim` of a vector layer.
2. Scale about the anchor.
3. Rotation about the anchor.
4. Position.
5. The motion's blur, in canvas pixels. A layer scaled to half is not blurred half as much.

So a vanishing point and a camera travel with the layer, a stroke is cut before it is stretched, and a stroke under an uneven scale is stretched with its shape. Opacities multiply: the one from the keys, a letter's from the motion, a path's from the SVG.

## Exactness

Times are exact fractions. A frame's values come from the project and the frame number alone, by `+ − × ÷`, so they are the same bits on every machine and in whatever order frames are asked for. A layer whose keys have brought it back to where it is placed draws the same pixels as one without keys. A keyed layer without a motion is one cached frame for as long as it holds still over a still picture.

A project that uses any of this answers `newer_format` in an engine older than contract 0.38.0. Projects that don't are read, hashed and drawn as before.

## Not yet

- A delay from part to part of an SVG. Keys on its parts there are: see [figures](figures.md).
- Text, soft masks, filters and pictures inside an SVG.
