# Groups

Text and vector layers that belong together can be put in a group and then be hidden, locked, moved, trimmed, animated or removed as one. The usual case is a page: dozens of lines and shapes that one camera moves over.

```json
[
  { "op": "add_text", "id": "heading", "text": "Results", "font": "<hash>", "size_px": 64, "x": 200, "y": 180, "group": "page/heading" },
  { "op": "add_vector", "id": "rule", "svg": "<hash>", "x": 200, "y": 210, "group": "page" },
  { "op": "set_group", "group": "page", "anchor": { "x": -400, "y": -200 }, "keyframes": [
    { "property": "scale", "keys": [{ "at": 1, "value": 1 }, { "at": 3, "value": 2.5, "ease": "smooth" }] },
    { "property": "position", "keys": [{ "at": 1, "value": { "x": 0, "y": 0 } }, { "at": 3, "value": { "x": 300, "y": 120 }, "ease": "smooth" }] } ] }
]
```

## Parts of a film

Clips, their sound and captions can be in a group too. A part of the film is then moved with everything in it: its pictures, sound, dissolves, captions and titles.

```json
[
  { "op": "group_range", "group": "boss fight", "start": 42, "end": 58 },
  { "op": "move_group", "group": "boss fight", "by": 5 }
]
```

`group_range` takes everything that lies wholly between `start` and `end`, in seconds of the timeline: clips, captions and layers. **Read the first note of its reply:** it begins with `LEFT OUT` and says how many clips, captions and layers lie there only in part, and names the first of each. Only after it comes what was put in. Without that line nothing was left out.

- A clip, caption or layer over an edge of the stretch is left out, and so is a layer without an end, such as a logo that is always there. What is linked with one of them stays out with it.
- **`split: true`** cuts the clips at `start` and `end`, picture and sound, so that they go in as far as they lie in it. Captions and layers are not cut, nor are clips of another group, which goes in whole or not at all.
- A group that lies wholly in the stretch goes in as it is, as `boss fight/card`, with its keys. One that lies there in part stays out whole.

### From a selection, and taking it apart

`clips` (picture and sound), `cues` (captions) and `layers` name things by their ids instead of a stretch:

| To | Send |
| --- | --- |
| make a group of a selection, or add to one | `{ "op": "group_range", "group": "boss fight", "clips": ["duel", "duel-sound", "music"], "cues": ["c12"], "layers": ["title"] }` |
| take single members out | `{ "op": "group_range", "group": null, "clips": ["music"] }` |
| give it another name | `{ "op": "rename_group", "group": "boss fight", "to": "final fight" }` |
| take it apart, with everything left where it is | `{ "op": "rename_group", "group": "boss fight", "to": null }` |
| move all of it in time | `{ "op": "move_group", "group": "boss fight", "by": 5 }`, or `delta_frames` |
| hide it, with its sound silenced | `{ "op": "set_group", "group": "boss fight", "hidden": true }` |
| lock it | `{ "op": "set_group", "group": "boss fight", "locked": true }` |
| shorten or lengthen it at one end | `{ "op": "trim_group", "group": "boss fight", "edge": "end", "to": 55 }` |
| remove all that is in it | `{ "op": "remove_group", "group": "boss fight" }` |

The name is the group: there is no other id. A thing named goes to exactly that group, out of the one it was in. An op that changes nothing is left out, as everywhere.

### What holds for one

- **Its clips stay on their tracks**, and other clips can lie between them on others. What is drawn over what, mutes, levels and ducks stay as they are.
- **[Linked clips](linked-clips.md) are in one group or in none.** Named in `group_range`, a clip takes those it is linked with along, and the reply says so. An edit that would part them is refused.
- **`group_range` with `group: null`** takes what it names out of the group it is in.
- **Moving** is judged by where everything comes to lie, so what is in the group never stands in its own way. Another clip or caption there is: the move is refused and names it, unless `push` makes room. A transition inside the group goes along. One to a clip outside goes when they no longer meet, and the reply says so.
- **`push: true`** makes room, by the rules of [`set_speed`](speed.md#with-groups): what comes later on the tracks of the part's clips, and captions after its own, move along by the same time, with all they are linked with. A clip in another group takes that whole group along, captions and titles too. When such a group has captions, every caption from the first of them on moves by the same time, in a group or in none. Dissolves stay, and a move to an earlier time closes up the same way. If something that has to move cannot, for a clip that stays or a locked track, the edit is refused and names it. Layers in no group stay where they are, and so do captions in none when no captions of a group go, and a note says how many clips left them behind.
- **To put a part behind others,** take it out of the way first, all in one edit. Here the second of three parts of 10 seconds goes to the end: `move_group` part 2 `by` 1000, part 3 `by` -10, part 2 `by` -990.
- **[Keyframes](#keyframes)** move, scale, turn and fade its clips as well. Captions stay where they are, and fade with it. `dx` and `dy` in `move_group` are for groups with nothing but layers.
- A locked track refuses every edit of what is on it, putting it in a group too, and a locked caption track that of a part with captions.
- **Putting two clips together** with `join_clips` takes both in one group or in none.
- **`set_captions`** leaves a caption whose id stays in its group. The reply says how many left one.
- **Hidden,** a part is in no picture and **its sound is silent**; the reply says so, also when something is put in a part that is hidden. Its captions are not drawn and not in `.srt` and `.vtt` files. The film keeps its length, nothing ducks under its sound, and a dissolve between it and a clip outside becomes a cut. This differs from hiding a video track, which leaves the sound.
- **Locked,** none of it can be edited, and nothing enters or leaves, until it is unlocked with `set_group` in an op of its own.
- **Trimmed** at one end, a clip, caption or layer that reaches past the new end is cut there; keys, fades and level changes follow as in `trim_clip`. When the group grows, those that were at the old end follow; a sound that is over sooner in its file than its picture ends there. One that would be gone refuses the op, and so does a picture whose file has no more to play.

### In the state

Each clip, picture or sound, in `timeline.clips`, each caption in `timeline.captions.cues` and each layer in `layers` has `group`, the whole path, such as `"boss fight"` or `"boss fight/title"`. It is left out for one that is in none. What is set on groups, `hidden` and `locked` among it, is in `layer_groups` as it always was. `timeline_inspect` lists every group in `groups` with its `clips`, `cues`, `layers`, `start` and `end`.

## Being in one

A layer names its group as a path, with `group` in `add_text`, `add_vector` or `set_layer`. `page/card` is a group inside `page`. A path has up to 8 names of up to 64 characters; upper and lower case differ. A group is there as soon as a layer names it. `set_layer` with `group: null` takes a layer out.

Being in a group changes nothing about the paint order: layers of a group need not lie next to each other. Titles cannot be in one.

## Editing one

| Op | What it does |
| --- | --- |
| `set_group` | `hidden`, `locked`, `anchor` and `keyframes`, below, and `follow`, to [stick to a point](moving-graphics.md#following-a-point) of a clip. Only what is given changes. |
| `move_group` | Moves every layer by `dx`, `dy` canvas pixels, and in time by `by` seconds or `delta_frames`. Position keys, and the group's own keys and anchor, go along. |
| `trim_group` | Moves one `edge` of the group in time, `to` a timeline second or by `delta_frames`. A layer past the new end is cut there. When the group grows, layers that were at the old end follow. A layer that would be gone refuses the op. A layer whose start moves takes its animation with it. |
| `rename_group` | `to` another path, which can be inside another group. `null` ungroups: the layers stay, in the group around it if there is one. Refused when a group of that name, or of the name a group inside would get, is there already, and when it leads into a locked one. `null` is also refused while the group is hidden, locked, or has keys, effects or a shutter of its own. |
| `remove_group` | Removes the group and every layer in it. |

Each acts on everything in the group, groups inside it too, is one op, and is undone as one.

## Hide and lock

`hidden` leaves everything in the group out of every picture. `locked` refuses edits to everything in it and to the group itself, and nothing enters or leaves. Both are stored once for the group, so a layer's own hide and lock are as they were when the group's are cleared. A group with a locked layer in it cannot be moved, trimmed, renamed or removed. See [hide and lock](hide-and-lock.md).

## Keyframes

A group's keys come on top of what each layer does: first the layer's motion and keys, then the innermost group, then the one around it.

- `at` is in timeline seconds, not from when a layer appears.
- `position` is how far the group is moved, in canvas pixels; `scale`, `rotation` and `opacity` are as for a layer. At rest they are 0, 0, then 1, 0 and 1.
- It scales and turns about `anchor`, in canvas pixels from the middle of the canvas, x to the right and y down. Without one that is the middle.
- A layer is drawn at most 100 times its size, by its own scale keys and those of all its groups together. An edit that asks for more is refused.
- `opacity` is that of the group's finished picture: see [one picture](#one-picture).
- `effect` with `effect`, the id of an effect of the group, and `param` sets what that effect takes: `{ "property": "effect", "effect": "soft", "param": "radius", "keys": [ … ] }`.
- With clips in the group, `scale` takes one number: a clip is scaled the same across and down.
- `keyframes` has an entry for each property to set, which replaces all keys of that property. An empty `keys` clears them.

Outlines are drawn afresh at the size they have in each frame, so words stay sharp however far a push goes in. A layer's `blur` is in canvas pixels and does not grow with the group.

## One picture

A group's opacity and its effects are of everything in it together, footage included. As it fades, no clip, layer or caption in it shows through another. Overlapping paths of one drawing can: each path of a layer fades by itself, as with the opacity of the layer.

```json
[
  { "op": "add_effect", "group": "boss fight", "effect": "blur", "radius": 12, "id": "soft" },
  { "op": "set_group", "group": "boss fight", "keyframes": [
    { "property": "opacity", "keys": [{ "at": 57, "value": 1 }, { "at": 58, "value": 0 }] },
    { "property": "effect", "effect": "soft", "param": "radius", "keys": [{ "at": 42, "value": 30 }, { "at": 43, "value": 0 }] } ] }
]
```

`add_effect`, `update_effect` and `remove_effect` take `group` where they take `clip` or `layer`. An effect sees the group as it is in the frame, after its keys have moved it, on a clear canvas: `radius` is in canvas pixels, and what lies outside the canvas it does not see. An effect that takes `time` counts from when the first thing in the group begins, hidden or not. The opacity comes after the effects.

**Nothing may lie in between.** A group with opacity keys or an effect must be one unbroken run in the order of drawing: video tracks from the lowest up, each layer with `below_track` just under that track, then the other layers. Something of nobody that is drawn between two things of the group, while all three are there, a transition at an end of a clip included, is refused, and the message names all three. Put it in the group too, or take it under or over all of the group. Hidden things count, so that showing one again breaks nothing. Groups that only move, scale or turn may have others in between.

A transition that mixes a clip of the group with one outside is refused too, when it is made by an effect file or one of the two is a photo or a video with transparency. A dissolve from one video to another is fine.

**Motion blur** is of the one picture too: with `shutter` in [`set_shutter`](effects-keyframes-transitions.md#motion-blur) on the group, all of it, footage included, blurs along the way the group's own keys take it. This comes before its effects and its opacity, needs a canvas of its own, larger than the picture by what the movement brings in, and lets others lie in between.

**Captions** lie over everything. They fade with their groups; its effects, and keys that move it, leave them alone.

**From one part to the next** there is no transition of its own. Let the second begin a little before the first ends, on tracks above it, and give it opacity keys from 0 to 1 over that time. A title of the first part that lies over all clips goes under the second with `below_track`, and the sounds cross with `set_fade`.

**Films from before contract 0.54.0** keep their state. A frame looks different only where a group was partly faded and two of its layers overlapped: they no longer show through each other. One in which something lies between such layers is drawn as it was, and can be edited, renamed and put in another group.

Drawing a group so takes another canvas on the graphics card, 17 MB at 1920 x 1080 and 66 MB at 3840 x 2160, a second one with effects, three in all with `glow` and `soft_shadow` (50 MB and 199 MB), and one more for each group inside it that needs its own. A frame in which a group is whole and has no effects, or nothing in it overlaps, takes none.

## Reading

`timeline_inspect` lists every group in `groups`: its layers, when the first appears and the last goes, and what is set on it. `hidden_layers` and `locked_layers` include layers hidden or locked with a group. `layer_inspect` without a layer gives each layer's `group` with its box. Full `project_status` has `group` on each layer and what is set on groups in `layer_groups`.

What is set on a group stays when its last layer leaves, for the next one to enter; `remove_group` clears it.

Contract 0.44.0, 0.52.0 for clips and captions in groups, 0.54.0 for keyframes of a group with clips and for effects on a group, 0.55.0 for its motion blur, and 0.70.0 for `follow`. An older engine answers `newer_format` for a project that uses them. Projects that don't are read, hashed and drawn as before.
