# Cutouts

`matte_make` cuts people out of a video: a matte that is white where the person is, linked to the project like any media and ready for `set_mask`. Use it for one person sharp over a soft background, with words behind them. The models run on your machine; the footage never leaves it.

```json
{ "project": "promo.toma", "clip": "sharp", "person": { "at": "55/2", "x": 215, "y": 170 } }
```

| Field | Meaning |
| --- | --- |
| `clip` | A video clip: the part of its source it plays, with what its transitions play past its ends. |
| `media`, `start`, `end` | Or a media file, by SHA-256 or file name, and a range of it in source seconds. |
| `person` | The one person wanted: a point on their face or chest. Without it, everyone. |
| `points` | Corrections. See below. |
| `download` | The user has agreed to download the models: the phrase the refusal gives, word for word. |

Points are in pixels of the source picture, from its top left, at a time in source seconds inside the range. The choice of a person holds through the whole range, both ways from the point, also where two people touch.

The reply has:

- `mask`, for `set_mask` on any clip of the same source. `set_mask` replaces the whole mask: when the clip has one, keep your other fields, but leave out `grow`.
- `sheet`, the contact sheet.
- `people`, everyone found, each with a point to ask for them by, and whether they are in the matte.
- `device`, the graphics card used, or `processor`.
- `warnings`, such as a stretch where the person was not found, or a point that took part of the person with it. Times in them can be passed back as they are.

Add transitions before making the matte. When one added later plays more of the source than the matte has, `timeline_inspect` warns: make the matte again with the same `clip` and set the new mask.

One matte covers at most 3600 frames, two minutes at 30 frames a second, not counting what transitions add to a clip. For longer, split the clip with `split_clip` and make a matte for each part.

## Look, then correct

Look at `sheet.path` before rendering. It shows the cutout over bright green, twelve frames from all parts of the range, **the most likely to be wrong first**, each marked with its source time. `sheet.frames` gives the same frames with a `doubt` and the reason.

Every frame shows the same part of the source picture, `sheet.shows`. A place `px`, `py` in a frame is `x = shows.x0 + px * (shows.x1 - shows.x0) / cell_width` in the source, and `y` likewise.

To correct it, call again with the same arguments and `points` added:

```json
"points": [
  { "at": "181/6", "x": 402, "y": 310, "belongs": true },
  { "at": "30", "x": 610, "y": 380, "belongs": false } ]
```

`belongs: true` is on something that is missing, and also mends the frames before and after it. `belongs: false` is on something extra. Cutting out everyone, `false` on a person leaves that person out.

**A piece of the room along the edge**, such as wall or writing that shows above someone's hair, takes one point:

1. Find a frame where it shows, on the contact sheet or with `render_png` over the background the film uses.
2. Put `belongs: false` on the plain part of it, right beside the edge of the person and in the middle of what is extra. For writing on a wall that is the wall, not the ink. Not on the hair.
3. Call `matte_make` again, and `set_mask` with the new mask.

What has the colour at the point goes, within a sixteenth of the picture's width of it, and so does anything as thin as handwriting there. It goes for as long as the place looks the same, which with a camera that stands still is the whole range. Hair and skin in front of it stay when their colour differs from it.

**Skin, grey hair or a light shirt before a wall of nearly the same colour cannot be told from it by colour.** There a point can take a thin edge of the person, at most about one part in eighty of the picture's width where both models see the person, and more where only one does. The sheet then shows those frames with the reason, and a larger loss is a warning. To keep a place whole, add a point on the person there with `belongs: true`: nothing within a thirty-sixth of the picture's width of it is taken, in the whole range. A `belongs: false` point also reaches less of the person the further from them it is.

A longer stretch of edge takes a point for each part.

The files are in `mattes`, beside the project. The same media, range, person and points give the matte that is already there, with `reused: true`.

## The models

The first call is refused with the size of the download, about 140 MB, and what it is for, even with `download: true`: nobody can have agreed before that. Ask the user, and when they agree call again with `download` set to the phrase in the refusal, word for word: the size and a short code. The size alone does not count. That holds in any session, also after the engine was started again. `download: true` holds only in the session that said so. Every file is checked by SHA-256 before it is used. A download that is cut off is no loss: the same call again goes on where it stopped. They go to `TOMADA_MODELS`, `models` in `TOMADA_HOME`, or the per-user Tomada data folder; delete that folder to remove them.

| | For | Licence |
| --- | --- | --- |
| [SAM 2.1 tiny](https://github.com/facebookresearch/sam2), Meta | which person is which | Apache-2.0, code and weights |
| [MODNet](https://github.com/ZHKKKe/MODNet), Ke et al. | the soft edge | Apache-2.0, code and weights |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime), Microsoft | running them | MIT; on Windows it comes with DirectML, under Microsoft's licence |

On Windows they run on the graphics card with the most memory of its own, if that is 3 GB or more, and take under 2 GB of it. Otherwise, on Linux and macOS for now, and when the card fails twice, they run on the processor, which is many times slower. They stay loaded for a minute, and so does what they made of the frames: a correction made in that time takes about half as long. Frames pass through one at a time.

**Memory.** On the processor the engine takes 1.4 to 2.1 GB while it works, more for larger pictures and on Linux, and up to 400 MB more for a two-minute range. With less than about 1.6 GB free, `matte_make` is refused with `out_of_memory` before it loads anything, and says how much is free: close other programs and call it again. If the memory runs out while it works, it stops with the same code and writes no matte. What it takes on a graphics card was not measured, so nothing is refused there. The speech model never stays loaded beside these.

## How it works

Five times a second SAM finds each person as a mask of their own and follows them. On every frame MODNet draws the edge. The masks say whose edge it is, fill what MODNet leaves out of a dark sleeve, and drop what it adds from the wall. Where the picture is still, the edge is held still. When the source is larger than what MODNet sees, the edge is drawn again along the full-size picture.

## Known limits

- A hand that moves fast away from the body can break up for a few frames, most of all over a background of a similar colour (looking more often does not mend it), and leave a gap in the sleeve it passes. The contact sheet puts such frames first.
- Faint scraps of furniture can stay beside a person who sits on it. Put a point with `belongs: false` on them.
- Thin dark lines right behind hair, such as writing on a wall, can be taken for hair. One point removes them: see above.
- Things people hold or sit on are not people: add them with a point.
- A person who leaves the picture and comes back needs a point with `belongs: true` when they are back.
