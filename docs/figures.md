# Figures: parts, joints and poses

An SVG layer can move inside itself. Every element of the file with an `id` is a part, a `<g>` as well as a path, and a part takes along what is inside it: the hand goes with the arm. New in contract 0.71.0. The guide for agents has a whole example: [characters](agent-guide.md#characters).

```jsonc
// Joints, shapes and poses. Only what is named changes; null takes it back.
{ "op": "set_figure", "layer": "pip",
  "parts": { "arm": { "pivot": { "x": 140, "y": 130 } },
             "mouth": { "shapes": { "open": "M85 90Q100 85 115 90Q100 120 85 90Z" } } },
  "poses": { "up": { "arm": { "rotation": -150 } }, "out": { "arm": { "rotation": -110 }, "mouth": { "shape": "open" } } } }
// From pose to pose: the whole figure, or one part and what is inside it.
{ "op": "set_keyframes", "layer": "pip", "property": "pose", "keys": [{ "at": 0, "value": "rest" }, { "at": 1, "value": "up", "ease": "back" }] }
{ "op": "set_keyframes", "layer": "pip", "part": "arm", "property": "pose", "repeat": 2, "keys": [ … ] }
// One value of one part.
{ "op": "set_keyframes", "layer": "pip", "part": "eyes", "property": "scale", "keys": [ … ] }
```

| Of a part | value | as drawn |
| --- | --- | --- |
| `position` | how far it is moved, in viewBox units | 0, 0 |
| `scale` | a number, or `x` and `y` | 1 |
| `rotation` | degrees clockwise | 0 |
| `opacity` | 0 to 1, times that of what is round it | 1 |
| `trim` | how much of its strokes is drawn, from their start, 0 to 1 | 1 |
| `shape` | of a path: the name of one of its `shapes` | `rest` |
| `pose` | the name of a pose | `rest` |

- **`pivot`** is a place in the viewBox, as the file is drawn. A part scales and turns about it, and without one about the middle of what it draws.
- **What counts:** a part's own keys of a property, else the pose keys of the part, else those of the part round it, else those of the layer. What a pose doesn't name is as drawn.
- **Order:** a part is scaled, turned and moved, then what is round it does the same to all of it, and last the keys of the layer itself.
- **Key times** count from the moment the layer appears, and can hang on [moments](moments.md). `repeat` writes the keys out so many times, each round from where the last one ended; with moments, all of them must hang on the same.
- **Shapes:** two paths with the same commands go into each other point by point. Others are cut into as many curves first, and begun where they fit best. A path that a clip path cuts keeps its shape.
- **`repeat`** ends each round on the value it began with.
- **Taking time out** (`take_out`, `speech_tighten`) moves these keys with the rest. A change from one pose or shape to the next that a cut goes through is played in the time that is left for it.
- **Opacity** of a group fades each path in it by itself, so what overlaps shows through. To fade a figure as one picture use the layer, or a layer group.
- **Copies** made with `<use>` move with what they copy, about the same joint. They, and groups, have no shapes.
- A gradient that is measured by its path's box keeps the box of the path as drawn while its shape changes.
- **Names** begin with a letter and have at most 24 bytes. A layer has at most 256 poses and 131,072 keys on its parts, 16,384 for one property of one, a part 256 shapes, and all shapes of a layer 512 KB of path data. A path whose dashes are counted in `pathLength` keeps its shape. An element inside another of the same id cannot be a part.

Not yet: motion blur and effects of one part, a clip path that moves apart from what it cuts, one key of a part changed alone (send its `set_keyframes` again).
