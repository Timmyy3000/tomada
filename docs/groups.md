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
  { "op": "group_range", "group": "boss fight", "clips": ["duel"], "cues": ["c12", "c13"], "layers": ["title"] },
  { "op": "move_group", "group": "boss fight", "by": 5 }
]
```

- **Its clips stay on their tracks**, and other clips can lie between them on others. What is drawn over what, mutes, levels and ducks stay as they are.
- **[Linked clips](linked-clips.md) are in one group or in none.** Named in `group_range`, a clip takes those it is linked with along, and the reply says so. An edit that would part them is refused.
- **`group_range` with `group: null`** takes what it names out of the group it is in.
- **Moving** is judged by where everything comes to lie, so what is in the group never stands in its own way. Another clip or caption there is: the move is refused and names it. A transition inside the group goes along. One to a clip outside goes when they no longer meet, and the reply says so.
- **To put a part behind others,** take it out of the way first, all in one edit. Here the second of three parts of 10 seconds goes to the end: `move_group` part 2 `by` 1000, part 3 `by` -10, part 2 `by` -990.
- **Keyframes, an anchor, `dx` and `dy`** are for groups with nothing but layers. Such a group can be inside a part, as `boss fight/title`, and its keys go along in time.
- A locked track refuses a move of what is on it, and a locked caption track that of a part with captions.

## Being in one

A layer names its group as a path, with `group` in `add_text`, `add_vector` or `set_layer`. `page/card` is a group inside `page`. A path has up to 8 names of up to 64 characters; upper and lower case differ. A group is there as soon as a layer names it. `set_layer` with `group: null` takes a layer out.

Being in a group changes nothing about the paint order: layers of a group need not lie next to each other. Titles cannot be in one.

## Editing one

| Op | What it does |
| --- | --- |
| `set_group` | `hidden`, `locked`, `anchor` and `keyframes`, below. Only what is given changes. |
| `move_group` | Moves every layer by `dx`, `dy` canvas pixels, and in time by `by` seconds or `delta_frames`. Position keys, and the group's own keys and anchor, go along. |
| `trim_group` | Moves one `edge` of the group in time, `to` a timeline second or by `delta_frames`. A layer past the new end is cut there. When the group grows, layers that were at the old end follow. A layer that would be gone refuses the op. A layer whose start moves takes its animation with it. |
| `rename_group` | `to` another path, which can be inside another group. `null` ungroups: the layers stay, in the group around it if there is one. Refused when a group of that name, or of the name a group inside would get, is there already, and when it leads into a locked one. |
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
- `opacity` multiplies each layer's. Two layers that overlap show through each other as the group fades; it does not fade as one flat picture. That is what a scene will be for.
- `keyframes` has an entry for each property to set, which replaces all keys of that property. An empty `keys` clears them.

Outlines are drawn afresh at the size they have in each frame, so words stay sharp however far a push goes in. A layer's `blur` is in canvas pixels and does not grow with the group.

## Reading

`timeline_inspect` lists every group in `groups`: its layers, when the first appears and the last goes, and what is set on it. `hidden_layers` and `locked_layers` include layers hidden or locked with a group. `layer_inspect` without a layer gives each layer's `group` with its box. Full `project_status` has `group` on each layer and what is set on groups in `layer_groups`.

What is set on a group stays when its last layer leaves, for the next one to enter; `remove_group` clears it.

Contract 0.44.0. An older engine answers `newer_format` for a project that uses groups. Projects that don't are read, hashed and drawn as before.
