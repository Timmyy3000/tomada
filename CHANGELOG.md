# Changelog

Significant changes to Tomada, its editing engine and desktop app, are collected here. The [interactive changelog](https://tomada.video/changelog/) lets you try selected effects in your browser.

## Unreleased

Nothing yet.

## 0.1.0-alpha.1

The first release, and the first public version of the desktop app. [Release notes](docs/releases/v0.1.0-alpha.1.md) list what works and the known limits.

### Desktop app for Windows

- Edit on a timeline: import, cut, trim, split, move and layer clips, with undo for every step.
- Mix sound, animate clips with keyframes, blur them and dissolve between them.
- Import captions from an SRT file, correct and style them, and burn them into the video.
- Ask Claude Code or Codex for an edit in the Agent panel and watch it change the open project.
- Export an MP4, or an editable copy of the project with its original media.
- [Install for one user](docs/install.md), without administrator rights. FFmpeg comes with it.

### Timeline and effects

- [Captions on the timeline](docs/captions.md): add, edit and style cues, burn them into previews and renders, and export them as SRT or WebVTT.
- [Split or trim a clip during a volume ramp](https://github.com/Timmyy3000/tomada/commit/349d1a8) while preserving the original level curve on the remaining audio.
- [Dissolve between adjacent video clips](https://github.com/Timmyy3000/tomada/commit/03517aa). Set how much of the transition falls on each side of the cut without moving the audio.
- [Animate position, scale, rotation, opacity and blur](https://github.com/Timmyy3000/tomada/commit/08ad734) with keyframes.
- [Stack and adjust blur effects](https://github.com/Timmyy3000/tomada/commit/fd452e4) on individual clips.

### Audio and graphics

- Inspect waveform peaks and find quiet passages. Mix tracks, fade clips and automatically lower music during dialogue.
- Edit multilingual titles and individual SVG paths. Animate letters, camera movement and stroke reveals.

### Projects and exports

- Save edits as revisions in a local `.toma` project. Branch from a previous cut, undo changes and compare rendered frames and audio.
- Preview a selected range, reuse unchanged frames across edits and export a cuts-only OpenTimelineIO timeline with a report of omitted effects.
- [Copy a project with its original media](docs/reference.md#export) into one folder that opens and edits on another machine.
- An export keeps its graphics memory from frame to frame instead of asking for it again each time, and a graphics card that runs out of memory or is reset gives an error rather than ending the engine.

The numbers in the [engine contract](docs/engine-process.md) describe API compatibility. They are separate from the release versions above.
