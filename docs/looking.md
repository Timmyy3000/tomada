# Looking at the picture

An agent that checks its work spends most of its time and context on turns and on pictures, not on the engine. These calls are made so that a look is one call, and no larger than it has to be.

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
- **How large:** the sheet is at most 1500 pixels a side and each picture as large as that allows, up to 640 wide. Twelve frames of 1920 by 1080 come at 489 by 275, sixty at 215 by 121. `cell_width` and `scale` say it.
- **`region`** shows only that part of the canvas of each frame, so it is larger.
- The pixels are those of `render_png` and `render_range` made smaller, and the same cache is used. Frames within about ten seconds of each other in a clip are read in one pass of the decoder, which is what makes a sheet quicker than as many calls.

`output` and `picture` work as they do for `render_png`.

## A file

With `output` the frame is written as a PNG at full size, exactly as it always was, and the reply has its path and hash and no picture. Give `picture: true`, or a `region` or `scale`, to have the picture as well; the file stays whole.

A reply with a picture has no `structuredContent`: some clients show that alone and would drop the image. Its text holds the same JSON.
