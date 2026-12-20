# otio_to_kdenlive.py

Turns a cuts-only timeline from `timeline_export` into a Kdenlive project that opens with every cut and source trim in place, ready for more editing. It writes the project file directly, because Kdenlive's own OTIO import loses source trims when the project is saved.

It is an optional helper. The engine does not use it, and it adds no dependency: Python 3.9 or later, standard library only, plus `ffprobe`, which Tomada already needs.

```
python3 scripts/otio_to_kdenlive.py out/first-cut/v2.otio out/first-cut/v2.kdenlive --report out/first-cut/v2.kdenlive.json
```

Open `v2.kdenlive` in Kdenlive. The command prints what it wrote, and `--report` saves the same facts as JSON.

| Option | Meaning |
| --- | --- |
| `--media-root DIR` | The folder all media must be inside. Relative links in the timeline resolve against it. Default: the folder of the `.otio` file. |
| `--report FILE` | Write the report as JSON. |
| `--ffprobe PROGRAM` | The `ffprobe` to use. Default: `TOMADA_FFPROBE`, then `ffprobe` on `PATH`. |
| `--melt PROGRAM` | Measure media with Kdenlive's `melt` instead of `ffprobe`. Not needed: both gave the same lengths and streams in testing. |

## What it writes

- One Kdenlive sequence with the timeline's canvas and frame rate, and one track for each video and audio track.
- Each clip at its timeline frames with its source trim. Gaps become blanks.
- Media links relative to the project file, with no absolute path anywhere in the project or the report. Move the project and its media together and it still opens.
- Picture and sound grouped where it can tell they belong together. OTIO has no such link, so this is inferred: a video clip and an audio clip with the same file, the same source frames and the same timeline frames become one group that selects and moves as one. The report lists every pair it made and every clip it left alone. Check it before moving clips.

The same input gives the same bytes.

## What is lost

The report lists these under `lost`:

- **Clip names.** Kdenlive shows a timeline clip under its file name. The names from the timeline are only in the report.
- **Exact times and clip ids.** `metadata.tomada` is not stored in the project.
- **Audio rate.** A Kdenlive project does not store one. Choose it when you render.

## Rendering, and one extra frame

The report gives the render range: frames `0 .. N-1` for an `N`-frame timeline.

- The project as written renders to exactly `N` frames with plain `melt project.kdenlive`.
- Once Kdenlive saves the project, it rewrites the end of the sequence in its own way, one frame past the last clip. Kdenlive's own renderer allows for this and still gives `N` frames. Plain `melt` on a saved project gives `N+1`, the last one black. Name the range to get `N`:

  ```
  melt saved.kdenlive in=0 out=119 -consumer avformat:out.mp4
  ```

- `kdenlive --render` on the project before Kdenlive has saved it renders at Kdenlive's default size and frame rate, not the project's. Open the project and save it first, or use `melt`.

## What it refuses

It stops with exit code 2 and writes nothing when it meets something it cannot write exactly:

- effects, markers, transitions, nested tracks, trimmed tracks, generated media, a timeline that does not start at zero
- a frame rate that is not a whole number, such as 30000/1001
- a cut that falls between frames, or a clip whose exact times in `metadata.tomada` disagree with its frames
- a trim that runs past the end of its file, or a clip on a track its file has no stream for
- media that is remote, missing, outside the media folder once symlinks are resolved, without a `media_sha256`, or whose SHA-256 differs from the one in the timeline
- an output that does not end in `.kdenlive`, or an output or report file that already exists. It never replaces a file.

## Checked with

Kdenlive 26.08.3 (AppImage, MLT 7.43) on Linux, with two timelines built from the first-cut media: one muted insert, and two inserts with different trims.

- The project opened without a recovery or missing-clip dialog, was saved with Save As, and reopened from the saved file.
- The project monitor showed the expected source frame on both sides of every cut.
- Dragging the picture moved its sound with it, the insert moved alone, and undo restored both.
- Renders of the written and the saved project, 120 frames each, were compared frame by frame with the sources. Every frame showed the expected file at the expected source time, and the sound was in sync to the sample.

Other Kdenlive versions are untested. The project is written in the 26.08.3 format (document version 1.1).

## Tests

```
python3 scripts/test_otio_to_kdenlive.py
```

Standard library only. The tests cover cut and trim values, the end frame, relative links, grouping, the report, every refusal and the no-replace rule. They do not need Kdenlive or `melt`. One test uses `ffmpeg` and `ffprobe` and is skipped without them.
