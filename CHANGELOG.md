# Changelog

## Unreleased

- **Effects as files.** Write a look in WGSL with a manifest of its parameters, store it in the project with `effect_create`, see it with `effect_test` and put it on a clip with `add_effect`. Numbers, colours and points can have keyframes. `effect_list`, `effect_read` and `effect_allow` go with it. Filters of one pass for now, on video clips and on text and vector layers, so words can glow, cast a shadow or change colour as one. See [docs/effect-files.md](docs/effect-files.md). Contract 0.39.0; a project that uses one needs this engine or a newer one, and all others open and render as before.
- **`colour_adjust`**, a built-in effect: exposure, white balance, contrast and saturation, each with keyframes.
- Text and vector layers can be on screen for part of the timeline, with a `start` and `duration` of their own.
- Keyframes move, scale, turn and fade a whole text or vector layer, with the operations clips use and an anchor to scale and turn about. See [moving graphics](docs/moving-graphics.md).
- A text or vector layer can be drawn below a video track, so words can pass behind a clip. `timeline_inspect` and `layer_inspect` report the drawing order.
- A film can be graphics alone: the timeline also ends with the last layer that has a duration of its own.
- Masks on video clips: a shape that can be keyframed, or a matte from a second video, with invert, grow and feather. See [masks](docs/masks.md).
- A batch no longer fails because one of its operations asks for what is so already: that one is left out, with a note. Errors about an operation that does not fit name it and its key, and `ease` can be left out in `set_keyframes`.
- New easings for every keyframe, on clips too: `back`, `spring` and `cubic_bezier`.
- Colours: an exported `.mp4` now says how its colours were made, and HD uses BT.709. Before, players showed HD exports with skin too red and yellow too orange. HD video that does not name its matrix is read as BT.709, as players read it, so a paused frame, playback and the export agree. Frames kept by an older engine are drawn again. An HD `.mp4` that an earlier Tomada exported does not name its colours: used as a source it now looks as players show it, slightly redder than when it was made. Render it again for the right colours; `.mkv` renders are not affected.
- Drawing one frame of many clips is much quicker: clips that are not in memory are decoded together, and what a preview decoded is kept, up to 128 MB, so that the frame is drawn again after an edit without decoding.
- Writing over an earlier frame or export no longer looks up every source file of the project each time. In a project with a thousand media files that took most of a second for each picture.
- Effects on text and graphics are drawn only where they show, and one that stands still is drawn once and laid over each new frame. An effect file can say how far from the ink it draws with `reach`; `effect_test` warns when that is too little. One without it is drawn from the moment its layer is on screen, also before the first letter appears, so a plate behind words no longer pops in with them.
- A render names an effect whose loop had to be stopped, in `warnings`.
- Contract 0.45.0. A project that uses these answers `newer_format` in an older engine.

## 0.1.0-alpha.1 (22 December 2026)

Tomada’s first public alpha is available for Windows. Edit video on the timeline yourself or ask your own Claude Code or Codex to make a cut. Each change appears in the open project, and you can undo it.

Read the [release notes](docs/releases/v0.1.0-alpha.1.md) for installation instructions, editing features and known limits.
