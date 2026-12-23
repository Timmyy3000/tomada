# Pictures: photos and logos

A PNG, JPEG or WebP file is media like a video, and a picture on the timeline is **a clip on a video track**. A photo in a sequence and a logo in a corner are the same thing.

```json
{"name":"media_import","arguments":{"project":"film.toma","path":"logo.png"}}
{"name":"edit_apply","arguments":{"project":"film.toma","expected_revision":4,"ops":[
  { "op": "add_clip", "id": "logo", "media": "<hash>", "stream": "video", "track": 5, "start": 0, "duration": 20 },
  { "op": "set_transform", "clip": "logo", "scale": 0.15, "x": 780, "y": -430 }
]}}
```

- **It is as long as you like.** A picture has no end of its own: `duration` is any length, `source_in` means nothing, and `trim_clip` goes outward without limit. `split_clip` and `join_clips` work as on video.
- **It keeps its shape.** A picture is placed with `framing` `fit`: as large as fits the canvas, whole. `scale` is of that size. `fill` covers the canvas, and `stretch`, the default of a video, distorts.
- **Transparency is kept.** What is on lower tracks, and layers placed with `below_track`, show through. Blur, effects, masks and opacity keep it too.
- **Everything a video clip takes, it takes:** `set_transform`, keyframes for position, scale, rotation and opacity, effects, masks and transitions. For a slow push into a photo, two scale keys are enough.
- **A dissolve** between clips one of which has transparency mixes the two, so that the one going out does not stay in the clear parts of the one coming in. Between others it is as it always was.

It cannot be in a group: those hold text and vector layers.

## What is read

- A photo that a phone wrote lying down stands upright: the orientation in its EXIF block is applied, and `width` and `height` are those of the upright picture.
- A picture may have 64 million pixels. It is drawn from a copy no larger than it is shown, at most 4096 pixels a side, in which each pixel is the mean of those it stands for. So a large photo in a small place does not shimmer, and does not take its full size in memory.
- Of an animated PNG the first picture is shown; an animated WebP is refused. Colour profiles are not applied.
- The file stays where it is, as a video does, and `project_export` copies it along.

A project with a picture in it needs contract 0.46.0. An older engine answers `newer_format`.
