# Editable type and vector paths

M2a adds two kinds of layer to a still or a timeline: **text** that is shaped the way its font intends, and **vector** art imported from SVG whose paths can be selected and edited one at a time. Both are edited with `edit_apply`, measured with `layer_inspect`, and stored in the project's history like every other edit.

| Placed | One word replaced | One path edited |
| --- | --- | --- |
| ![Placed](editable-type/type-1-placed.png) | ![Headline](editable-type/type-2-headline.png) | ![Path](editable-type/type-3-path.png) |

The frames come from `scripts/editable_type.py`, which drives the real server over MCP. See [Reproduce](#reproduce).

## Text layers

`add_text` draws one line. For each line the engine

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

**Nothing is drawn wrong in silence.** If no font in the chain has a character, the edit is refused and the message names the character; there is never a missing-glyph box. A glyph with no outline (a colour or bitmap glyph) is refused too. `layer_inspect` reports `clipped` when outlines leave the canvas.

`add_title` from M0 is still there and unchanged: it places glyphs one by one with no shaping. It now refuses text that needs shaping and points to `add_text`.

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

Each path is selectable by id: its own `id` attribute, or `path-N` by document order (counting from 1) when it has none. `layer_inspect` lists the paths in paint order with their path data, fill, opacity, fill rule, outline bounds and measured ink.

`update_path` edits one path and leaves every other path alone:

```json
{ "op": "update_path", "layer": "mark", "path": "play", "d": "M46 38L88 60L46 82Z", "fill": "#ffd166" }
```

A value replaces the SVG's own. `null` returns that field to the SVG's own value. A field left out is not changed. The SVG asset itself is never modified; the layer keeps the edits by path id.

### The SVG subset

Accepted: `<svg>` with a `viewBox` (or a plain or `px` `width` and `height`), `<g>`, `<path>` with every path command including arcs, `transform`, `fill` (`#rgb`, `#rrggbb`, `rgb(r, g, b)`, `black`, `white`, `none`), `fill-rule`, `fill-opacity`, `stroke`, `stroke-width`, `stroke-opacity`, `stroke-linecap`, `stroke-linejoin`, `stroke-miterlimit`, `stroke-dasharray`, `stroke-dashoffset`, `opacity` on a path, and the same properties in a `style` attribute. `<title>`, `<desc>`, `<metadata>` and an empty `<defs>` are skipped.

Everything else is refused at import with an `unsupported` error that names the element or attribute and its line and column: dashes in percent, gradients and patterns, `<rect>`, `<circle>` and the other basic shapes, `<text>`, `<use>`, `<image>`, `<style>` elements, clip paths, masks, filters, markers, hidden elements, and `opacity` on a group. Convert shapes to paths before importing. Strokes and drawing them by length are described in [motion.md](motion.md).

## Limits

| | |
| --- | --- |
| Text | one line, 1 to 512 characters, horizontal. No line breaking, no vertical text |
| Fonts | static OTF or TTF outlines. Up to 8 fallback fonts. No colour or bitmap glyphs, no font features or language tags to choose |
| Ranges | up to 64 per text layer; each range is measured from pixels in a listing |
| Tracking | added between clusters; any value other than 0 turns `liga` and `clig` off. It does not stretch cursive joins |
| SVG | 1 MiB, 1000 paths, 100,000 commands per path, 32 levels of nesting |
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
