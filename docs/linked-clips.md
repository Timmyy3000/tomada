# Linked clips

Picture and sound are separate clips. Linked, an edit of one is an edit of both: one step, and one undo.

```json
{ "op": "add_clip", "id": "talk", "media": "<hash>", "stream": "video", "start": 0, "duration": 8, "sound": true }
```

`sound` puts the sound of the file down with its picture. `true` takes the lowest audio track that is free there, and passes by those that are locked, muted, ducked or for music; a number names one. When `track` is left out, the picture takes the lowest free video track. The sound is the clip `talk-sound`. If it ends before the picture in the file, it is that much shorter. `gains` go to the sound.

## What goes for both

`move_clip`, `trim_clip`, `split_clip`, `join_clips` and `remove_clip` of a linked clip:

- **Move:** the other moves by the same exact time. `track` is for the named clip only.
- **Trim:** each keeps its place against the other. Two edges at one time stay at one time; edges that lie apart, as in a J or L cut, both move by the same amount. A sound that only ends sooner because its file does goes level with the picture when both are trimmed inward, and out to the end of its file again.
- **Split:** both are cut at the same moment, and the second halves are linked with each other. When only one lies under the cut, that one is cut, and the other stays with the part beside it. The parts of a separated clip stay separated.
- **Join:** both cuts are closed. A sound that is not cut there goes with the whole.
- **Remove:** both go.

If the other cannot follow, for a locked track, a taken place, a fade at the cut or the end of its file, nothing changes, and the refusal names it and says why.

The reply's `notes` say which clips came along.

**`alone: true`** on any of these leaves the other as it is. The two stay linked at their new distance, and move on together from there.

When one batch has the same kind of edit for both clips, each does what its own operation says, and nothing happens twice.

## Linking and separating

```json
{ "op": "link_clips", "clips": ["talk", "talk-sound"], "linked": false }
{ "op": "link_clips", "clips": ["talk", "music"] }
```

Neither moves a clip. Clips linked at a distance keep it. Up to 8 can be linked, such as one picture and the sound of several microphones. When a batch names some of them, the others follow the first that is named.

In the state a clip has `link`, a name that linked clips share. A clip that was separated has a link that no other clip has. A clip without `link` was never linked: nothing is linked by itself, and projects from before contract 0.50.0 have none. `project_status` with `detail` `start` lists under `linked` which clips go with each.

The history stores the edits of each clip, not of the link, so what was done can be read and undone without knowing about links. A project that has linked clips needs contract 0.50.0; an older engine answers `newer_format`.
