# Editable type and vector paths

M2a adds two kinds of layer to a still or a timeline: **text** that is shaped the way its font intends, and **vector** art imported from SVG whose paths can be selected and edited one at a time. Both are edited with `edit_apply`, measured with `layer_inspect`, and stored in the project's history like every other edit.

| Placed | One word replaced | One path edited |
| --- | --- | --- |
| ![Placed](editable-type/type-1-placed.png) | ![Headline](editable-type/type-2-headline.png) | ![Path](editable-type/type-3-path.png) |

The frames come from `scripts/editable_type.py`, which drives the real server over MCP. See [Reproduce](#reproduce).

## Text layers

`add_text` draws a line, or [several](#several-lines). For each the engine

1. orders it with the Unicode bidirectional algorithm, so right-to-left text can sit inside a left-to-right line and the other way round
2. cuts it where the script or the font changes. The font is chosen per grapheme: `font` first, then each of `fallback` in order
3. shapes each piece with [HarfRust](https://github.com/harfbuzz/harfrust), using the font's own OpenType rules: joining forms, required and standard ligatures, kerning, and mark positioning for combining accents
4. flattens the glyph outlines and rasterises them on the same Rust/wgpu path as everything else

```json
{ "op": "add_text", "id": "greeting", "text": "مرحبًا بالعالم · Tomada",
  "font": "<Inter hash>", "fallback": ["<Noto Sans Arabic hash>"],
  "size_px": 72, "x": 1216, "y": 640, "align": "right" }
```

`font` and `fallback` take a name instead of a hash: `DM Sans 700` or another [bundled font](reference.md), which needs no import, or the name of a font file the project has, with or without its ending. Capitals, spaces and hyphens do not matter, and `Bold` is 700. Stored are the hashes. A family alone, such as `Inter`, means its one font; when the project has several, the refusal lists them.

`x`, `y` is a point on the baseline. `align` says whether that point is the left end, the middle or the right end of the line, whatever the direction of the text. `direction` is `auto` (from the first strongly directional character), `ltr` or `rtl`.

**Nothing is drawn wrong in silence.** If no font in the chain has a character, or no single one has a letter together with its marks, the edit is refused and the message names all such characters at once, up to 20 for each operation, and those of texts, captions and 3D words further on in the edit, as far as they can be told before the edit is made; there is never a missing-glyph box. A glyph with no outline (a colour or bitmap glyph) is refused too. `layer_inspect` reports `clipped` when outlines leave the canvas.

`add_title` from M0 is still there and unchanged: it places glyphs one by one with no shaping. It now refuses text that needs shaping and points to `add_text`.

### Several lines

A line break, `\n`, in `text` starts a new line:

```json
{ "op": "add_text", "id": "headline", "text": "Cut the film\nnot the corners", "font": "DM Sans 700",
  "size_px": 120, "x": 960, "y": 480, "align": "center", "line_height": 1.1 }
```

`y` is the baseline of the first line. The next lies `line_height` times `size_px` lower, 1.2 when it is left out, and `line_height` is from 0.1 to 10. Each line is aligned to `x` by itself. An empty line leaves its room, and spaces right before a break don't count. Nothing wraps by itself: `layer_inspect` says how wide a layer is.

It stays one layer in everything else. Letters that `set_motion` moves one after another go on from the end of a line to the start of the next, `word_times` counts words through all lines, a range can reach over a break, and the layer's box, which its anchor and its keys go by, is round all lines. A project with a line break needs contract 0.90.0 to open.

### Named ranges

A range names characters `start .. end` of a text layer, end exclusive, counted in Unicode code points. Both ends must sit on grapheme boundaries, so a range cannot separate a letter from its accent.

```json
{ "op": "set_range", "layer": "headline", "range": "word", "start": 9, "end": 14 }
```

Ranges are the stable handles for the parts of a line. They live in the project state, so they are saved, replayed, branched and undone with it.

### Editing text without losing ranges

`edit_text` replaces characters `start .. end` with new text. `start == end` inserts; an empty text deletes.

```json
{ "op": "edit_text", "id": "headline", "start": 9, "end": 14, "text": "second" }
```

| A range that… | after the edit |
| --- | --- |
| ends at or before `start` | keeps its numbers |
| starts at or after `end` | shifts by the change in length |
| contains the replaced span, or is exactly it | grows or shrinks with it |
| is cut through by the span, or would be left empty | **the edit is refused**, naming the range |

An insertion exactly at a range's start goes before it; at its end, after it.

`update_text` with a new `text` works out the smallest replacement between the old and new text, in whole graphemes, and applies the same rules. `"Open the first cut"` to `"Open the final cut"` replaces three characters, and a range on `first` now holds `final`. If that replacement would cut through a range, pass the new `ranges` in the same `update_text`.

With a left-aligned, left-to-right line, nothing before the edit moves. The one exception is a letter whose shape depends on its new neighbour, such as half of a ligature or a joining form. With `center` or `right` the line is re-anchored, so everything moves.

### Measuring text

`layer_inspect` on a text layer returns, besides the ink box of the whole layer:

- `shaping.direction`, `shaping.width` and the `runs` (characters, script, direction, font)
- `shaping.clusters`, left to right: the characters each cluster covers, its glyph names, font and advance box. A ligature is one cluster over several characters; a letter with combining marks is one cluster with several glyphs
- for every named range: its text, its advance boxes on screen (`rects`, more than one where a direction change splits it), its outline bounds, and `ink_bounds` measured from pixels with that range drawn alone. `whole_clusters` is false when the range covers only part of a ligature; the bounds then include the whole ligature

Before there is a layer, `measure` answers the same for texts you are still placing. Up to 64 at once, and nothing in the project changes:

```json
{ "project": "film.toma", "measure": [{ "text": "Tomada", "font": "DM Sans 700", "size_px": 120 }, { "text": "edits", "font": "DM Sans 400", "size_px": 120, "tracking_px": 2 }] }
```

Each answer has `width` (how far the line runs), `next` (where a text that goes on from it starts, counted from its own start: `width` and once the `tracking_px`; to the left in Arabic or Hebrew), `height` and `ascent` (from the top of the line to its foot, and to the baseline, which is the `y` of a text layer) and `ink`, the box round the letters counted from the left end of the baseline. The numbers are those the layer will have. `font`, `fallback`, `tracking_px` and `direction` are given as in `add_text`; a bundled font that is measured doesn't come into the project. A space at the end of a text counts, so `next` of `"Tomada "` says where a word after it begins. A text with `\n` in it is measured whole, with `line_height` as in `add_text`: `width` is that of the widest line, and `height` goes from the top of the first to the foot of the last. A counter is measured with `number`, as at its `value`: `{ "text": "{number} km", "number": { "value": 100 }, … }`. Its digits all have the room of the widest, so a plain `100` is narrower.

## Vector layers

Import an SVG with `asset_import` (`kind: "svg"`), then place it:

```json
{ "op": "add_vector", "id": "mark", "svg": "<hash>", "x": 64, "y": 56, "scale": 1.5 }
```

A plain shape needs no file. `path` is SVG path data in canvas pixels, `fill` its colour (white when left out), and `x` and `y` move it:

```json
{ "op": "add_vector", "id": "bar", "path": "M0 0H400V80H0Z", "fill": "#ff8000", "x": 64, "y": 600 }
```

The engine stores it as an SVG of the project and the op with its hash, so older engines open it too. Its one path is called `path`.

`x`, `y` is where the top-left corner of the SVG's `viewBox` goes; `scale` is canvas pixels per viewBox unit.

Each path is selectable by id: its own `id` attribute, or `path-N` by the order they are drawn in (counting from 1) when it has none. `layer_inspect` lists the paths in paint order with their path data, fill, opacity, fill rule, outline bounds and measured ink.

`update_path` edits one path and leaves every other path alone:

```json
{ "op": "update_path", "layer": "mark", "path": "play", "d": "M46 38L88 60L46 82Z", "fill": "#ffd166" }
```

A value replaces the SVG's own. `null` returns that field to the SVG's own value. A field left out is not changed. The SVG asset itself is never modified; the layer keeps the edits by path id.

What it does to a path with a gradient: a `fill` takes the gradient's place, and `null` brings it back. A new `d` keeps the gradient; one counted in the path's box is stretched over the new box, one in user units stays where it is. `opacity` fades it as any other. A gradient itself, and a stroke, are changed in the SVG file. `layer_inspect` gives `fill` and `stroke` of such a path as `url(#id)`, with the gradient's id in the file.

`trim` in [`set_motion`](motion.md) draws a stroke with a gradient by its length: the colours stay in their place along the whole path. Keys of the layer move, scale and turn a gradient with its path. No key changes the colour of one path; an effect such as `colour_adjust` changes those of the whole layer.

### The SVG subset

What logos are made of is drawn as a browser draws it, from Figma, Illustrator, Inkscape and Sketch:

- **Paths and shapes:** `<path>` with every path command, `<rect>` with round corners, `<circle>`, `<ellipse>`, `<line>`, `<polyline>` and `<polygon>`. A shape is a path from then on: `layer_inspect` lists it with its path data, and `update_path` changes it.
- **Colours and gradients** for `fill` and `stroke`: `#rgb`, `#rrggbb`, `rgb(r, g, b)`, a colour's name, `currentColor`, `none`, and `url(#id)` of a `<linearGradient>` or `<radialGradient>`, with a colour behind it for when there is no such gradient. A gradient can have either of the `gradientUnits`, a `gradientTransform`, a `spreadMethod`, a focus, up to 256 stops with `stop-opacity`, and take from another with `href`, wherever in the file it stands.
- **Groups:** `<g>` and `<a>`, with `transform`, whatever passes on to what is in them, and `opacity`, which fades a group as one picture.
- **`<use>`** of anything in the same file, `<symbol>` without a `viewBox` among it, which shows in the `width` and `height` of the `<use>`, its own, or the whole picture, unless its `overflow` is `visible`. What it draws is a path of its own, called by the id of the `<use>` when that draws one thing, and `path-N` otherwise.
- **`clip-path`** with a `<clipPath>` of paths and shapes, on a path, a group or a `<use>`.
- **`<mask>` that is a clip path in other words,** as Figma and Sketch write one: solid white shapes, or solid ones in any colour with `mask-type: alpha`, up to the area of the mask. Without strokes, gradients or opacity in it.
- **Strokes:** `stroke-width`, `stroke-opacity`, `stroke-linecap`, `stroke-linejoin`, `stroke-miterlimit`, `stroke-dasharray` and `stroke-dashoffset`. See [motion.md](motion.md) for drawing them by length.
- **Properties** as attributes, in `style`, and in a `<style>` element by class, id or element name, with `!important`.

`<svg>` needs a `viewBox`, or a `width` and `height` in plain numbers or `px`. Titles, descriptions, metadata, an editor's own elements, and definitions nothing refers to are skipped, and so is what is hidden with `display` or `visibility`.

**Refused by name,** with the line and column, so that no file looks different from what it says: `<text>` (turn it into outlines first, or use a text layer), masks with greys, gradients or see-through parts, filters, patterns, markers and blend modes, pictures inside the SVG, scripts and animation, an `<svg>` in another, style rules that need more than a class, an id or a name, and everything that would be loaded from elsewhere.

Three things differ from a browser. What lies outside the `viewBox` is drawn as well. A path with an `opacity` of its own fades its fill and its stroke each by itself, so half of the stroke's width shows the fill below. And a layer that fades, by its `opacity` or its keys, fades path by path; with an effect on the layer it fades as one picture.

## Limits

| | |
| --- | --- |
| Text | 1 to 512 characters, horizontal, with lines broken where it says `\n`. Nothing wraps by itself, no vertical text |
| Fonts | static OTF or TTF outlines. Up to 8 fallback fonts. No colour or bitmap glyphs, no font features or language tags to choose |
| Ranges | up to 64 per text layer; each range is measured from pixels in a listing |
| Tracking | added between clusters; any value other than 0 turns `liga` and `clig` off. It does not stretch cursive joins |
| SVG | 1 MiB, 1000 paths, 100,000 commands per path, 32 levels of nesting, those `<use>` brings in counted too, 4 MiB of path data with everything used again. 256 stops in a gradient, 100 shapes in a clip path, 64 clip paths round one path, 4 faded groups inside each other. 2000 selectors and 20,000 declarations in `<style>`, 100 entities. Lengths up to a million |
| Work | Beside these, the work a drawing is is counted: every value read, style matched and element gone to as it is read, every line segment, dash, round end and cut as it is placed and in each frame, and every pixel gone over as it is painted, whatever asks for it and however often. A file that repeats long things too often is refused with a sentence that says so. It is a count and not a time, so the answer is the same on every computer. Of 380 real logos the heaviest takes 8% of it, 4000 pixels large. An old drawing can be refused by it only with some hundreds of shapes that each fill the canvas, or millions of line segments. Painting is counted in canvases, so without a graphics card the heaviest drawing that is taken can need about a minute for a frame at 1920 × 1080 |
| Path edit | 65,536 bytes of path data |
| Path detail | a path may flatten to at most 1,000,000 line segments at the size it is placed; the edit that would pass this is refused |
| Vector layer | uniform scale above 0 up to 10,000; no rotation or skew of the layer |

The tests cover Latin and Arabic. `check_shaping.py` also compares Greek and Cyrillic with HarfBuzz. Other scripts, Hebrew and Indic among them, go through the same code and are untested.

## Reproduce

```
cargo build
python3 scripts/editable_type.py --server target/debug/tomada-mcp --root out/editable-type --check docs/editable-type
```

The script places the card, replaces one word, edits one path, undoes both, and checks on the way that the untouched ranges, paths and layers report exactly what they did before. `--check` compares the four PNGs with the ones in this directory byte for byte. They were rendered with Mesa llvmpipe (LLVM 20.1.2, Mesa 25.2.8); pixel identity is promised for the same adapter and driver only.

To compare the shaping with the HarfBuzz reference library:

```
uv run --with uharfbuzz python scripts/check_shaping.py --server target/debug/tomada-mcp --root out/check-shaping
```

It shapes eight lines in four scripts both ways and requires the same glyphs, clusters and advances.
