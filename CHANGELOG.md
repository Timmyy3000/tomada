# Changelog

## Unreleased

- **Effects as files.** Write a look in WGSL with a manifest of its parameters, store it in the project with `effect_create`, see it with `effect_test` and put it on a clip with `add_effect`. Numbers, colours and points can have keyframes. `effect_list`, `effect_read` and `effect_allow` go with it. Filters of one pass for now, on video clips and on text and vector layers, so words can glow, cast a shadow or change colour as one. See [docs/effect-files.md](docs/effect-files.md). Contract 0.39.0; a project that uses one needs this engine or a newer one, and all others open and render as before.
- **`colour_adjust`**, a built-in effect: exposure, white balance, contrast and saturation, each with keyframes.
- Text and vector layers can be on screen for part of the timeline, with a `start` and `duration` of their own.
- Keyframes move, scale, turn and fade a whole text or vector layer, with the operations clips use and an anchor to scale and turn about. See [moving graphics](docs/moving-graphics.md).
- A text or vector layer can be drawn below a video track, so words can pass behind a clip. `timeline_inspect` and `layer_inspect` report the drawing order.
- A film can be graphics alone: the timeline also ends with the last layer that has a duration of its own.
- New easings for every keyframe, on clips too: `back`, `spring` and `cubic_bezier`.
- Contract 0.38.0. A project that uses these answers `newer_format` in an older engine.

## 0.1.0-alpha.1 (22 December 2026)

Tomada’s first public alpha is available for Windows. Edit video on the timeline yourself or ask your own Claude Code or Codex to make a cut. Each change appears in the open project, and you can undo it.

Read the [release notes](docs/releases/v0.1.0-alpha.1.md) for installation instructions, editing features and known limits.
