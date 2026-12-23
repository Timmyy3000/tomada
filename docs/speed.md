# Speed

`set_speed` changes how a clip goes through its source. For now it holds a frame.

## Hold a frame

```json
{ "op": "set_speed", "clip": "talk", "speed": 0, "at": 12, "duration": 2 }
```

The frame that shows at `at`, in seconds of the timeline, stays on screen for `duration` seconds. `at` can be anywhere in the clip, and at its end, where the last frame is held.

`sound` says what the clip's linked sound does meanwhile:

| `sound` | |
| --- | --- |
| `on` | The default. The sound goes on under the held frame, and the picture is back in step with it after. Nothing moves. At the end of a clip the sound runs on as far as its file and the next clip on its track allow. |
| `pause` | The sound waits. What is behind the frame moves by `duration`, picture and sound, and there is silence meanwhile. |

For sound that ends at the frame, use `pause` and remove the sound behind it.

**When there is no room,** because a later clip is in the way, nothing changes, and the refusal says how much is missing. With `push: true` the later clips on those tracks move along, together with what they are linked with. Clips on other tracks, layers and captions stay where they are; a note says so when captions lie behind the frame.

## What it leaves

The clip is cut, and the hold is a clip of its own between the parts: `talk`, `talk-hold`, `talk-after`. It has the transform, effects and mask the clip has at that moment, with keys at the value they had then, and can be trimmed to any length, moved or removed like any other. Each part of the sound is linked with the part of the picture it belongs to. One undo takes all of it back.

In the state the hold has `speed` 0, and `source_in` is the time of its frame. An effect that reads the time and a matte stand still with it. A cuts-only export writes it as a freeze frame.

A picture holds still already: make its clip longer with `trim_clip`. A project with a held frame needs contract 0.50.0.
