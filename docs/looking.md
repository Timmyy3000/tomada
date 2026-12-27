# Looking at the picture

An agent that checks its work spends most of its time and context on turns and on pictures, not on the engine. These calls are made so that a look is one call, and no larger than it has to be.

## Before the first edit

```json
{"name":"project_status","arguments":{"project":"film.toma","detail":"start"}}
```

One short reply with what is in the project and what there is to use: the summary (revision, canvas, frame rate, duration), `clips` in the order they play, `layers` in paint order with their words and times and, for a 3D scene, the names of its `parts`, `media` and `assets` by name with the hash that edits take, `bundled_fonts`, and `effects` by name with when to use each. Forty of each are listed at most, and `more` counts the rest; of a scene's parts there are 20 entries, where `ring0 … ring8 (9)` is one, and `more_parts` counts the rest; `detail: "full"` has every setting.

## One frame

```json
{"name":"render_png","arguments":{"project":"film.toma","frame":90}}
```

The reply has the picture as an MCP image, beside a text with the revision, the hash of the pixels and `picture`: its width, height and `scale`. No file is written.

- **It is small by default.** The whole canvas is halved until its longer side is at most 1000 pixels: a 1920 by 1080 frame comes as 960 by 540, a 640 by 360 one as it is.
- **For small print or fine edges give `region`**, a part of the canvas in its pixels: `{"x0":600,"y0":400,"x1":1000,"y1":600}`. It comes at full size.
- `scale` sets the size of either, up to 1, which is every pixel.
- **Nothing in a reply is larger** than 2000 pixels on its longer side, or 3 MB as a PNG. What was asked for beyond that comes smaller, with its `scale` and `limited: true`.

`only` gives some layers and clips on a clear background, cut to what shows, so it takes no `region`.

## Many frames at once

```json
{"name":"render_sheet","arguments":{"project":"film.toma","start":12,"end":20,"every":"1/2"}}
```

One picture comes back, with the frames small beside each other, from left to right and down, and under each its time in seconds and its frame number. `frames` in the reply lists the same.

- **Which frames:** `frames`, a list in the order to show them, or `start`, `end` and `every` in seconds. Without any of these, 12 frames spread evenly over the timeline. A sheet has at most 60.
- **The frames that matter:** `moments` chooses them, inside `start` and `end` when those are given, and `why` in the reply says what each is. `cuts` takes the last frame before and the first after each edge of a video clip, and of a transition the frame before it, its middle and the frame after it. `keys` takes the first and last frame of each layer and clip that moves, every key, and where a motion's tracks begin and end. `all` takes both. `of` narrows them to one layer, clip or group: `{"of":"title"}` alone is enough to check a move. When there are more than 60, the first 60 are shown and `next_start` is the `start` for the rest.
- **How large:** the sheet is at most 1500 pixels a side and each picture as large as that allows, up to 640 wide. Twelve frames of 1920 by 1080 come at 489 by 275, sixty at 215 by 121. `cell_width` and `scale` say it.
- **`region`** shows only that part of the canvas of each frame, so it is larger.
- The pixels are those of `render_png` and `render_range` made smaller, and the same cache is used. Frames within about ten seconds of each other in a clip are read in one pass of the decoder, which is what makes a sheet quicker than as many calls.

`output` and `picture` work as they do for `render_png`.

## Where an edit put things

`edit_apply` answers with `layers`: each text or vector layer the edit added or changed, those of a changed group and, after a change of the canvas, all of them.

```json
{"revision":12,"layers":[{"layer":"title","frame":84,"bounds":{"x0":212.4,"y0":480.1,"x1":1960.2,"y1":611.8},"leaves":["right"]}], ...}
```

- `bounds` is the upright box round its outlines, in canvas pixels to a tenth. It is absent when the layer is hidden or clear throughout.
- `leaves` names the edges of the canvas it goes past, and `outside` is true when none of it is on the canvas. Neither is there when it lies inside.
- A layer that moves is measured **where it settles**: at `frame`, the middle of the longest time it holds still, so a title that slides in and out is judged by where it rests. It is looked at 13 times across its time on screen; one that never rests is measured at the last of those at which it shows.
- At most 20 layers are listed; `more_layers` counts the rest. `layer_inspect` measures the ink itself, at any frame.

## A file

With `output` the frame is written as a PNG at full size, exactly as it always was, and the reply has its path and hash and no picture. Give `picture: true`, or a `region` or `scale`, to have the picture as well; the file stays whole.

A reply with a picture has no `structuredContent`: some clients show that alone and would drop the image. Its text holds the same JSON.
