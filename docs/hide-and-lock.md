# Hide and lock

Video tracks, audio tracks and text and vector layers can be hidden or locked. Both are stored in the project: they survive a restart, an agent sees them, and they are edits that can be undone and differ from branch to branch.

```json
{ "op": "set_track", "stream": "video", "track": 1, "hidden": true },
{ "op": "set_track", "stream": "audio", "track": 0, "locked": true },
{ "op": "set_layer", "layer": "title", "hidden": true, "locked": true }
```

| | Leave it out | Lock it |
| --- | --- | --- |
| Video track | `hidden` | `locked` |
| Audio track | `muted` | `locked` |
| Text or vector layer | `hidden` | `locked` |
| Caption track | `set_caption_track` with `hidden` | `set_caption_track` with `locked` |

`stream` is `audio` when left out. Titles made with `add_title` have neither.

## Hidden

- Hidden things are in no picture: previews, stills, renders and exports to another editor, which list them as dropped. They stay in the project.
- A hidden clip covers nothing. What it hid shows, as if its track were not there. Its media need not even be present to render.
- The film keeps its length, also when the last clip or layer is hidden.
- The sound of a video clip is an audio clip of its own. Hiding the picture leaves it; mute its track as well.
- `layer_inspect` still measures a hidden layer, and says that it is hidden.

## Locked

An edit that would change something locked is refused. The message says what is locked and which operation unlocks it. A batch with such an edit is refused whole.

- **A video track** holds its clips, with all they carry, and the transitions between them. Nothing can be added to it or taken from it.
- **An audio track** holds its clips and its role, level and duck.
- **A layer** holds everything about it.
- **Always free:** hide, mute and the lock itself. To unlock and edit in one batch, unlock in one operation and edit in a later one.

What else can touch something locked:

| | |
| --- | --- |
| Ripple edits | A ripple is a batch that moves clips on several tracks. If any of them is on a locked track, the whole batch is refused, so tracks never slip out of step unnoticed. Leave the locked track out, or unlock it. |
| `move_track` | A locked track cannot be moved. Others can move past it: it then has another number, with its clips, hide and lock as they were. |
| `set_canvas`, `set_timeline_rates` | Allowed. They change the whole project, and locked things go along as everything does. |
| Undo and redo | Always work. They return to a state that was there before, lock included. |
| A duck | An unlocked music track still ducks under the clips of a locked voice track, and a locked music track under those of an unlocked one: the rule is held, not where other clips are. |

A whole [group](groups.md) of layers is hidden or locked with `set_group`.

## Seeing them

`timeline_inspect` lists every video track in `video_tracks` and every audio track in `tracks`, with what is set on them, and the ids in `hidden_layers` and `locked_layers`. Full `project_status` has them on the timeline's `video_tracks` and `audio_tracks` and on each layer. `timeline_diff` names `video_tracks` in `sections` when a video track's hide or lock differs.

Contract 0.41.0. An older engine answers `newer_format` for a project that uses them. Projects that don't are read, hashed and drawn as before.

Layers of a project without a timeline can be hidden and locked too; only `start`, `duration` and `below_track` need one. Locking redraws nothing: frames in the cache are used as before.

A project in which a layer was removed and the removal undone holds the operation `restore_layer`, with or without anything hidden or locked. Engines older than 0.41.0, the first alpha among them, answer `newer_format` for it.
