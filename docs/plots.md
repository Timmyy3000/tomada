# Graphs from a formula

```json
{ "op": "set_plot", "group": "wave", "y": "sin(x)", "x": [0, "2*pi"], "start": 2, "draw": 6 }
{ "op": "set_plot", "group": "wave", "y": "sin(2*x)" }
```

The first makes a graph that draws itself, the second changes its formula and nothing else. New in contract 0.67.0.

| Field | | At first |
| --- | --- | --- |
| `group` | the group its layers are in, and what their ids begin with | |
| `y` | the formula, in `x` | |
| `x` | from where to where: numbers, or formulas such as `"2*pi"` | 0 to 2 pi |
| `range` | the lowest and highest value shown | what the curve needs |
| `frame` | `x`, `y`, `width`, `height` of the axes, in canvas pixels | the middle of the canvas |
| `start`, `duration` | timeline seconds | 0, to the end |
| `draw` | seconds the curve takes. The axes come in the second before | 5 |
| `color`, `ink` | of the curve; of the axes and words | `#4cc9f0`, white |

**A formula** has `x`, numbers, `pi`, `e`, `+ - * / ^`, brackets and sin, cos, tan, asin, acos, atan, sinh, cosh, tanh, exp, ln, log (to 10), sqrt and abs. `2x` and `(x+1)(x-1)` multiply. It is at most 500 characters and is worked out once, at 481 places, when it is asked for. Nothing is worked out while a frame is drawn.

**It becomes ordinary layers**, called after the group: `wave-axes`, `wave-x0` and on, `wave-y0` and on, `wave-curve`, `wave-formula`, `wave-point`, `wave-value`. The point goes evenly to the right, and the curve is drawn as far as it is. Asked again, those layers are made anew in the same place of the order, so what was changed on them by hand goes; other layers in the group stay. What the graph was asked with is kept in the file of its curve.

**Gaps:** where the formula has no value, or one outside `range`, nothing is drawn, and the point and its value are away. From one side of a pole to the other there is no line. A formula that grows past all bounds needs `range`.

Not yet: fractions and roots set as in print, several curves in one graph, a start that hangs on a moment.
