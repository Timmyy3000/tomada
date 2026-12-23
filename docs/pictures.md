# Pictures: photos and logos

A PNG, JPEG or WebP file is media like a video, and a picture on the timeline is **a clip on a video track**. A photo in a sequence and a logo in a corner are the same thing.

```json
{"name":"media_import","arguments":{"project":"film.toma","path":"logo.png"}}
{"name":"edit_apply","arguments":{"project":"film.toma","expected_revision":4,"ops":[
  { "op": "add_clip", "id": "logo", "media": "<hash>", "stream": "video", "track": 5, "start": 0, "duration": 20 },
  { "op": "set_transform", "clip": "logo", "scale": 0.15, "x": 780, "y": -430 }
]}}
```

- **It is as long as you like.** A picture has no end of its own: `duration` is any length, and `trim_clip` goes outward without limit. `split_clip` and `join_clips` work as on video.
- **It has a clock of its own**, for effects that read the time. It starts at 0 with the clip, whatever `source_in` you give, and a trim or a split changes no frame: `source_in` in the state says where the clock stands at the clip's start, below 0 when the start was trimmed outward.
- **It keeps its shape.** A picture is placed with `framing` `fit`: as large as fits the canvas, whole. `scale` is of that size. `fill` covers the canvas, and `stretch`, the default of a video, distorts.
- **Transparency is kept.** What is on lower tracks, and layers placed with `below_track`, show through. Blur, effects, masks and opacity keep it too. A mask on a picture is a shape, or a [matte](masks.md): a video whose brightness says what shows, for a photo that is wiped in or painted on. It plays from the picture's start, or from `matte_start` on its clock, and holds its last frame when the picture goes on longer.
- **Everything a video clip takes, it takes:** `set_transform`, keyframes for position, scale, rotation and opacity, effects, masks and transitions. For a slow push into a photo, two scale keys are enough.
- **A dissolve** with a picture on either side mixes the two, so that nothing of the one going out stays beside a photo of another shape, or in the clear parts of a logo, and vanishes at the end. Between videos it is as it always was.

## Words over and under it, and a card that moves as one

Text and graphics are drawn over every clip unless they say otherwise. `below_track` puts a layer under the clips of a track: with the picture on track 1, `"below_track": 1` draws the words behind it and in front of track 0. `timeline_inspect` lists the order.

A picture cannot be in a group yet: those hold text and vector layers. To move a card made of a photo and words together, put the words in a group and give the photo keys at the same times with the same easing. A group moves by an offset and scales about the middle of the canvas, and a clip's position is measured from that middle, so with the group at offset `d` and scale `s`, a photo resting at `p` with scale `q` goes to position `d + s·p` and scale `s·q`:

```json
[{ "op": "set_group", "group": "card", "keyframes": [
    { "property": "position", "keys": [{ "at": 1, "value": { "x": 0, "y": 0 } }, { "at": 2, "value": { "x": 60, "y": -40 }, "ease": "smooth" }] },
    { "property": "scale", "keys": [{ "at": 1, "value": 1 }, { "at": 2, "value": 2, "ease": "smooth" }] }] },
 { "op": "set_keyframes", "clip": "photo", "property": "position", "keys": [{ "at": 1, "value": { "x": -30, "y": 10 } }, { "at": 2, "value": { "x": 0, "y": -20 }, "ease": "smooth" }] },
 { "op": "set_keyframes", "clip": "photo", "property": "scale", "keys": [{ "at": 1, "value": 0.25 }, { "at": 2, "value": 0.5, "ease": "smooth" }] }]
```

A group's keys count in seconds of the timeline and a clip's from the clip's own start: for a clip that starts at 3 s, take 3 from each time. An opacity on the group goes on the photo as the same opacity.

## What is read

- A photo that a phone wrote lying down stands upright: the orientation in its EXIF block is applied, and `width` and `height` are those of the upright picture.
- A file that is damaged or cut off is refused at import.
- A picture may have 64 million pixels. It is drawn from a copy no larger than it is shown, at most 4096 pixels a side, in which each pixel is the mean of those it stands for. So a large photo in a small place does not shimmer, and does not take its full size in memory.
- Of an animated PNG the first picture is shown; an animated WebP is refused. Colour profiles are not applied.
- The file stays where it is, as a video does, and `project_export` copies it along.

## Videos with transparency

A video that has transparency is drawn with it, as a clip on a higher track over what is below. ProRes 4444 in MOV and VP9 in WebM are the usual ones; FFV1, QuickTime Animation and PNG in MOV work too. One file is enough: place its `video` stream and, for its sound, its `audio` stream.

- `media_import` answers `"clear": true` in `video`, and the engine marks the clip the same way when it is added. Leave `clear` out of `add_clip`.
- Transform, opacity, keys, effects, masks, transitions, splits and trims keep the transparency. A dissolve with such a clip on either side mixes the two, as with a logo.
- The colours are taken as **straight**, not as multiplied by the transparency already. Files do not say which they are. When soft edges look too dark, export the file again with straight (unmatted) alpha.
- `framing` is `stretch`, as for any video. Give an overlay of another shape `fit`.
- **A clip from before contract 0.50.0 stays the whole rectangle it was**, with its matte if it has one. To show the transparency, import the file again, remove the clip and add it again without the matte. The import changes no clip: it only asks the file, which older versions did not.
- In a live preview, a jump to a place with such a clip waits for the sharp frame: there are no soft copies of it.
- What is below is decoded and drawn as well, and VP9 is read by a slower decoder. A file with an alpha channel in which nothing is transparent costs the same: export it without one.

A project with such a clip needs contract 0.50.0.

## Known limits

- An effect on a small logo is drawn at the size the logo fits the canvas at and made smaller after that. A `radius` or another size in pixels shrinks with it.
- A picture that 0.4.0 split or trimmed at its start keeps the clock it was given then, which began again at 0.

A project with a picture in it needs contract 0.48.0, and 0.49.0 once one was split, trimmed at its start or given a matte. An older engine answers `newer_format`.
