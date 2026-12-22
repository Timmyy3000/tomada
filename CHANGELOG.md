# Changelog

## Unreleased

- Security: a path in a project is judged before the disk is asked about it. A project from somebody else could name a file on a network server, and drawing it on Windows contacted that server, which may be sent sign-in details. Such paths are refused untouched unless you allowed a folder there yourself.
- Security: a media file can no longer make the engine read other files or open network connections. A playlist named as a video, such as an ffconcat, HLS or DASH file, is refused. The engine reads MP4, MOV, M4V, M4A, MKV, WebM, WAV, MP3, FLAC, AAC and OGG, and MPEG-TS, AVI, AIFF and W64 under one of those names, by what a file holds and not by its name.
- **Effects as files.** Write a look in WGSL with a manifest of its parameters, store it in the project with `effect_create`, see it with `effect_test` and put it on a clip with `add_effect`. Numbers, colours and points can have keyframes. `effect_list`, `effect_read` and `effect_allow` go with it. Filters on video clips and on text and vector layers, so words can glow, cast a shadow or change colour as one. See [docs/effect-files.md](docs/effect-files.md). Contract 0.39.0; a project that uses one needs this engine or a newer one, and all others open and render as before.
- **`glow`** and **`soft_shadow`**, for words, graphics and clips: light that spreads from what is lit, and a shadow that also falls outside a clip smaller than the frame.
- **`block_wipe`**, a transition in which the next picture opens through a grid of blocks, a little further in every frame. `add_transition` takes it, and any effect file of kind `transition`, with `params`.
- Effect files can read a wide, smooth blur of their picture with `soft`, and draw past the edge of a clip with `past_edge`.
- **`colour_adjust`**, a built-in effect: exposure, white balance, contrast and saturation, each with keyframes.
- Text and vector layers can be on screen for part of the timeline, with a `start` and `duration` of their own.
- Keyframes move, scale, turn and fade a whole text or vector layer, with the operations clips use and an anchor to scale and turn about. See [moving graphics](docs/moving-graphics.md).
- A text or vector layer can be drawn below a video track, so words can pass behind a clip. `timeline_inspect` and `layer_inspect` report the drawing order.
- A film can be graphics alone: the timeline also ends with the last layer that has a duration of its own.
- Masks on video clips: a shape that can be keyframed, or a matte from a second video, with invert, grow and feather. See [masks](docs/masks.md).
- `matte_make` cuts people out of a video, everyone or one person of several, on your own machine: a matte for `set_mask`, with a contact sheet that shows the frames most likely to be wrong first, and points to correct it. See [cutouts](docs/cutouts.md). The project format is unchanged by it.
- A batch no longer fails because one of its operations asks for what is so already: that one is left out, with a note. Errors about an operation that does not fit name it and its key, and `ease` can be left out in `set_keyframes`.
- An engine can be allowed to read single files outside its folders (`--file`, `--file-list`, and `files` in the app's record), so a project that links one clip in Downloads does not open all of Downloads.
- Groups of layers, one inside another: hide, lock, move, trim, rename or remove a group as one, and move, scale, turn and fade it with keyframes, which draws words sharp at every size of a push. See [groups](docs/groups.md).
- Hide and lock for video tracks, audio tracks and layers, stored in the project. See [hide and lock](docs/hide-and-lock.md).
- For editing by hand in an app: `render_png` can draw a frame `without` some layers and clips, or `only` those on a transparent background; `layer_inspect` without a layer gives the box of everything that shows; `asset_read` gives back an embedded font or SVG.
- New easings for every keyframe, on clips too: `back`, `spring` and `cubic_bezier`.
- Colours: an exported `.mp4` now says how its colours were made, and HD uses BT.709. Before, players showed HD exports with skin too red and yellow too orange. HD video that does not name its matrix is read as BT.709, as players read it, so a paused frame, playback and the export agree. Frames kept by an older engine are drawn again. An HD `.mp4` that an earlier Tomada exported does not name its colours: used as a source it now looks as players show it, slightly redder than when it was made. Render it again for the right colours; `.mkv` renders are not affected.
- Drawing one frame of many clips is much quicker: clips that are not in memory are decoded together, and what a preview decoded is kept, up to 128 MB, so that the frame is drawn again after an edit without decoding. That is some 15 pictures of 1080p or hundreds of small ones: a frame made of more full-size clips than fit still decodes the rest at each edit.
- Rendering a range is quicker: source frames are read ahead, and finished ones go into the cache and to the encoder, while the next is drawn.
- Exporting a whole film runs below normal priority on Windows, so that the computer stays usable meanwhile.
- Writing over an earlier frame or export no longer looks up every source file of the project each time. In a project with a thousand media files that took most of a second for each picture.
- Effects on text and graphics are drawn only where they show, and one that stands still is drawn once and laid over each new frame. An effect file can say how far from the ink it draws with `reach`; `effect_test` warns when that is too little. One without it is drawn from the moment its layer is on screen, also before the first letter appears, so a plate behind words no longer pops in with them.
- A render names an effect whose loop had to be stopped, in `warnings`.
- Fixed: circles and other curves under a scale could leave bright one-pixel lines to the right edge of the shape.
- A push into a large page draws only what shows.
- History: a short list of steps in pages, each with who made it, when, and how much it added, removed and changed; `edit_undo` with `to` makes everything as it was at an earlier step, as one new edit. Undo and redo say what they took back. See [history](docs/history.md).
- Bundled fonts are found however their name is written ("dm sans", "DMSans-700"), and a font that is not found is answered with the names of those there are.
- Contract 0.46.0. A project that uses these answers `newer_format` in an older engine.

## 0.1.0-alpha.1 (22 December 2026)

Tomada’s first public alpha is available for Windows. Edit video on the timeline yourself or ask your own Claude Code or Codex to make a cut. Each change appears in the open project, and you can undo it.

Read the [release notes](docs/releases/v0.1.0-alpha.1.md) for installation instructions, editing features and known limits.
