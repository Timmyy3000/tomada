# Graphs from a formula

```json
{ "op": "set_plot", "group": "wave", "y": "sin(x)", "x": [0, "2*pi"], "start": 2, "draw": 6 }
{ "op": "set_plot", "group": "wave", "y": "sin(2*x)" }
```

The first makes a graph that draws itself, the second changes its formula and nothing else. New in contract 0.75.0.

| Field | | At first |
| --- | --- | --- |
| `group` | the group its layers are in, and what their ids begin with | |
| `y` | the formula, in `x` | |
| `x` | from where to where: numbers, or formulas such as `"2*pi"` | 0 to 2 pi |
| `range` | the lowest and highest value shown | what the curve needs |
| `frame` | `x`, `y`, `width`, `height` of the axes, in canvas pixels | the middle of the canvas |
| `start`, `duration` | timeline seconds | 0, to the end |
| `index` | the place of its lowest layer in the paint order, from 0 | on top |
| `draw` | seconds the curve takes. The axes come in the second before | 5 |
| `color`, `ink` | of the curve; of the axes and words | `#4cc9f0`, white |
| `formula`, `point`, `value` | `false`: without the formula in words, the point that runs along the curve, or its value | all three |

**A formula** has `x`, numbers (`1e-3` too), `pi`, `e`, `+ - * / ^`, brackets and sin, cos, tan, asin, acos, atan, sinh, cosh, tanh, exp, ln, log (to 10), sqrt and abs. `2x` and `(x+1)(x-1)` multiply. It is at most 500 characters. It is worked out once, when it is asked for, and more closely where the curve bends, ends or tears: nothing is worked out while a frame is drawn. Above the axes it stands as a person writes it, on one line: `x²`, `e^(−x²)`, `√x`, `2 · 3 · x`.

**It becomes ordinary layers** in the group: `wave-axes`, `wave-x0` and on, `wave-y0` and on, `wave-curve`, `wave-formula`, `wave-point`, `wave-value`. The point goes evenly to the right, and the curve is drawn as far as it is, with a key for each frame. A curve that takes more than 1,200 frames has one for every second, third and so on, and between them the point goes straight.

**Asked again**, those layers are made anew, each in its place of the order. The graph stays where its group was moved to, in time and on the canvas, keeps the length it was trimmed to, and is found under a new name of the group too. A layer that was hidden, put below a track, blended, hung on a moment or put in another group stays so. What else was changed on those layers by hand goes; other layers in the group stay. What the graph was asked with is kept in the file of its curve.

**Without some of it** (contract 0.101.0): `{ "op": "set_plot", "group": "wave", "formula": false, "point": false, "value": false }` leaves the axes and the curve. The graph stays so when it is asked again, until one is `true`; it then comes right over the curve, whatever its place was before. While the graph is without one, a layer of your own can have its name, such as `wave-value`: it is yours, and has to go before the graph can have that again. An older engine opens such a project and draws it the same; only when it is asked for the graph again there, all three come back.

**Gaps:** where the formula has no value, or one outside `range`, nothing is drawn, and the point and its value are away. From one side of a pole or a jump to the other there is no line. A formula that grows past all bounds needs `range`, and one that goes up and down many hundred times a shorter `x`.

**For an app:** `project_status` with `detail: "full"` lists the graphs there are as `graphs`, beside `state`. It is worked out when asked and no part of the state. New in contract 0.77.0.

```json
"graphs": [{ "group": "wave", "y": "sin(x)", "frame": { "x": 268.8, "y": 259.2, "width": 1344, "height": 626.4 }, "axes": "wave-axes", "curves": ["wave-curve"], "points": ["wave-point"], "values": ["wave-value"], "formulas": ["wave-formula"], "numbers": ["wave-x0", "wave-y0"] }]
```

A layer that was deleted or put in another group is in none of the lists. A graph without its curve, or one in no group, is not listed. `y` is what was asked for, cut at 120 letters. `frame` is where the axes lie now, in canvas pixels, also after the group was moved or the formula changed, and before what keys of the group do. It is left out when the axes and the curve do not lie together any more, or one of them has a scale or keys of its own. Without graphs, `graphs` is left out. A graph in a [scene](film-scenes.md) has the id of that scene as `sequence`; one of the film itself has none.

Limits: `x` and `range` within ±1,000,000,000. `draw` ends while the graph is there. Left out, it is 5 s, or as long as `duration` leaves.

On another canvas (`set_canvas`) it keeps its size: give a new `frame`.

Not yet: fractions and roots set as in print, several curves in one graph, `start` that hangs on a moment, going back to a range found by itself once one was given.
