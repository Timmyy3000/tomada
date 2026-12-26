# 3D shots

`shot_make` draws a shot with Blender from a script an agent wrote, and links it to the project: a video with a clear background, for `add_clip` like any other.

```json
{ "project": "film.toma", "name": "cup", "script": "…", "settings": { "colour": [0.8, 0.05, 0.03] }, "seconds": 2 }
```

| Field | Meaning |
| --- | --- |
| `name` | What the shot is called: letters, digits, spaces, `-` and `_`. |
| `script` | JavaScript for Blender. Without it, that of the last shot of this name. |
| `settings` | What the script reads from `params`. Without a script, only what changes. |
| `seconds` | Up to 60, and at most 1,800 frames. The frame rate is the project's. |
| `quality` | `preview` (a quarter of the canvas each way), `half` or `final`. |
| `minutes` | The most it may take, default 5. When its first frame shows that all of it would take longer, it stops there and says about how long. |
| `download` | The user has agreed to download Blender: the phrase the refusal gives, word for word. |

The reply has the `media` to place, a `sheet` of frames to look at, and `took_s`. The guide's topic `shots` says how a script is written and has a whole example.

## What is kept

Film, sheet, and a `.json` with script and settings are in `shots`, beside the project. A change makes another film and never replaces one. The same script, settings, length and quality give the film that is there, with `reused: true`. `replace_media` puts the new film in the clip of the old one, and all else of the clip stays. It does the same with a film from your own Blender or any other program.

`project_export` copies the film if a clip uses it, but **not the script and settings**. To go on changing a shot in the copy, copy the `shots` folder too. Playing and exporting a film with shots needs no Blender.

## Blender

It comes as [Baku](https://github.com/anomalyco/baku) 0.7.5, Blender 5.3 for agents, GPL 3 or later, with its source at the same place. Tomada downloads it from there when the user agreed, checks its SHA-256, and runs it as a program of its own. It isn't part of Tomada. It goes to the same folder as the [cutout models](cutouts.md#the-models), about 1 GB; delete `baku-0.7.5` there to remove it.

| | Download |
| --- | --- |
| Windows x64 | 317 MB |
| Mac with Apple silicon | 203 MB |
| Linux x64 | 343 MB, and it needs `zstd`, X11 and OpenGL libraries |

For now shot_make works on Windows and Linux. On macOS it says it is not available yet; a shot made on another computer still plays and exports here. It draws on the processor. A 2-second shot at 960 by 540 took 1.5 to 6 minutes on small machines, one frame at 1920 by 1080 up to a minute.

## A script is a program

**Nothing in a project runs by itself.** Opening, playing and exporting start no script; only a call of `shot_make` does. A script that came with a project isn't run by its name either: the call shows it, and it runs only when it is given as `script`.

**It is always shut in.** It can read Blender's own files and those parts of the system that any program needs to start. It writes in one temporary folder, which goes with the shot, has no network, and is one program that starts no other. When this cannot be had on a computer, `shot_make` refuses, and nothing runs.

| | How | Memory |
| --- | --- | --- |
| Linux 5.13 or newer | Landlock and seccomp | limited |
| Mac | `sandbox-exec` | watched, and ended when it holds too much |
| Windows | an AppContainer without capabilities, in a job | limited |

What this can't promise:

- A fault in the system itself could let a program out. On Linux and a Mac the walls refuse what is known to go round them, not everything there will ever be.
- On Linux and a Mac a script can ask whether a file exists and how large it is, not read it.
- On Windows the system gives each such program a small folder of its own beside those of other apps. Tomada removes it after the shot.
- On Windows a disk without permissions, as many USB sticks are, may be readable.
- What it could read of the system it could draw into the shot. It has no way to send it to anybody that we know of.
