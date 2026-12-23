# Masks

A mask decides which part of a video clip's picture shows. What it hides lets the tracks below show, and the layers between them. `set_mask` gives a clip one, replaces it, or with `null` removes it.

## One person sharp, the rest soft

One clip and one call. `matte_make` returns a `mask`: keep its fields, and add how soft the rest is:

```json
{ "op": "set_mask", "clip": "talk", "mask": { "matte": "<matte hash>", "matte_start": "4", "clean_edge": 1, "background_blur": 30 } }
```

The person takes no part in the blur, so nothing of them is smeared round them. For a focus pull, set keys on `background_blur`; at 0 the picture is as it was filmed.

**Two people sharp** before one soft room take one matte of both: `matte_make` without `person`, or with a point on the second. Two clips with a matte each would blur the other one.

## With words behind them

Put the same clip on two tracks, at one `start` and `source_in`, with the same matte. The lower shows only the soft background, the upper only the person, and the words go between:

```json
{ "project": "promo.toma", "expected_revision": 3, "ops": [
  { "op": "add_clip", "id": "soft",  "media": "<hash>", "stream": "video", "track": 0, "start": 0, "source_in": 4, "duration": 5 },
  { "op": "set_mask", "clip": "soft", "mask": { "matte": "<matte hash>", "matte_start": "4", "background_blur": 30, "background_only": true } },
  { "op": "add_clip", "id": "sharp", "media": "<hash>", "stream": "video", "track": 1, "start": 0, "source_in": 4, "duration": 5 },
  { "op": "set_mask", "clip": "sharp", "mask": { "matte": "<matte hash>", "matte_start": "4", "clean_edge": 1 } },
  { "op": "add_text", "id": "words", "text": "BEHIND", "font": "<hash>", "size_px": 400, "x": 960, "y": 680, "align": "center", "below_track": 1 } ] }
```

Then look at a few frames with `render_png` before rendering the range. `matte_make` makes the matte: see [cutouts](cutouts.md).

## The mask

Exactly one of these says what shows:

| Field | What shows |
| --- | --- |
| `svg` | What an imported SVG paints, by how opaque it is. Its colours do not matter. |
| `path` | The inside of SVG path data, such as `"M100 80H500V400H100Z"`. |
| `matte` | A second video, by its brightness: white shows, black does not, grey is in between. |

And for any of them:

| Field | Meaning |
| --- | --- |
| `invert` | Show what would be hidden and hide what would show. |
| `grow` | Move the edge outward by up to 100 pixels, or inward when negative. Corners grow round. |
| `feather` | Soften the edge by up to 100 pixels, half to each side: a Gaussian with σ = feather / 3, after `grow`. |
| `background_blur` | Show the rest after all, blurred by this radius (0 to 100 pixels, σ = radius / 3) as if what the mask shows were not there: the gap is filled from around it. Where it shows the whole frame there is nothing to fill from, and the picture stays. |
| `background_only` | With `background_blur`: show only that background, for things that go in front of it and behind the person. |

And for a `matte` alone:

| Field | Meaning |
| --- | --- |
| `clean_edge` | 0 to 1. Where the edge is part see-through the picture still has the old background in it, a pale rim on a dark page. At 1 it takes the colour of what shows beside it. How see-through each pixel is, is read from the picture within what the matte leaves open: the steps of a coarse matte become soft, and a matte that jumps shows less. It cannot bring back hair the matte leaves out, and where the person and the room have the same colour the matte decides alone. Leave out `grow` with it, which makes a hard edge of soft hair again. `matte_make` gives 1 in its mask; elsewhere it is 0. |

`set_mask` replaces the whole mask, so keep your other fields. To change one field, send the others again.

**A shape** is in canvas pixels as the clip lies without a transform: draw it over a frame of the untransformed clip and it fits. `x`, `y` and `scale` place an SVG as `add_vector` does; for a path they move and size its coordinates.

**A matte** covers the clip's source picture edge to edge, whatever its own size and shape (one of another shape is stretched to it), and belongs to the clip's source. Each source frame takes the matte frame nearest to it in time, so trimming, moving, cutting and joining the clip never puts them out of step. A matte of part of the source starts at `matte_start`, in seconds of the source. Outside the matte, its first or last frame is held, and `timeline_inspect` warns. On a [picture](pictures.md) a matte plays by the picture's own clock, from its start on, and `timeline_inspect` does not warn where it holds. Import the matte with `media_import`; it is linked, checked and copied along like any media. Brightness is 0.2126 R + 0.7152 G + 0.0722 B of the encoded values. Lossless or high-quality mattes give the cleanest edges.

## Where it applies

After the clip's framing and its whole effect stack, effect files included, and before its transform. A blurred clip has a crisp mask; what an effect file made see-through stays so inside it; a masked clip scales, turns and moves with its mask. `feather` and `grow` are pixels at transform scale 1. A clip with a mask never hides the tracks below by itself, except where `background_blur` shows the whole picture.

## Keyframes

The keyframe operations take `"property": "mask"` with a `param`:

```json
{ "op": "set_keyframes", "clip": "sharp", "property": "mask", "param": "position", "keys": [
  { "at": 0, "value": { "x": 0, "y": 0 } }, { "at": 2, "value": { "x": 240, "y": 0 }, "ease": "smooth" } ] }
```

| `param` | value | mask |
| --- | --- | --- |
| `position` | `{ "x", "y" }`: stands for the mask's `x` and `y` | shape |
| `scale` | 0 to 100, or `{ "x", "y" }`; 1 is the size it is given at | shape |
| `rotation` | degrees clockwise | shape |
| `feather`, `grow` | stand for the fields | any |
| `clean_edge` | stands for the field | matte |
| `background_blur` | stands for the field, which the mask must have | any |

Scale and rotation are about the shape's middle: of the viewBox, or of the path's outline. As for every key of a clip, times are seconds on the clip, and trims and cuts keep each key on its picture. A new mask keeps the keys of the one it replaces; removing the mask removes them.

The outline itself has no keys. For something that changes shape, such as a person, use a matte.

## Notes

- A mask is worked out at the size the clip's framing gives, so a transform that enlarges the clip enlarges its edge. The picture keeps the source's full detail.
- Clips whose masks differ are not joined. A cuts-only export lists each mask as dropped.
- Contract 0.40.0; `clean_edge`, `background_blur` and `background_only` 0.50.0. An older engine answers `newer_format` for a project with what it does not know.
