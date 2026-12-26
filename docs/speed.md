# Speed

`set_speed` plays a clip faster, slower or backwards, goes over from one speed to another, or holds a frame.

## Faster and slower

```json
{ "op": "set_speed", "clip": "talk", "speed": 2 }
{ "op": "set_speed", "clip": "talk", "duration": 3 }
```

`speed` is as many times as filmed: 2 is twice as fast, `"1/2"` half as fast, from 1/100 to 100. Or give `duration`, how long the clip is to last, and the speed follows from it exactly. Speed 1 is as filmed again.

- **The clip keeps its start** and the stretch of its source it plays. Four seconds at speed 2 last two.
- **What it is linked with** changes with it, picture and sound, and stays in step to the sample.
- **Keys, fades and level changes** keep their place in the source, so they come sooner in a faster clip. Mattes and effects that read the time go by the source.
- **The pitch follows:** the sound is higher when faster and lower when slower, as from a tape, and a note in the reply says so. That is `pitch: "follow"`, the only one there is yet, so it can be left out. Keeping the pitch is not built yet, and `keep` is refused.
- **When a later clip is in the way** the edit is refused, and says how much room is missing. With `push: true` the later clips on those tracks, and all they are linked with, move along by the same time, so a sound that begins before its picture still does; they close up when the clip gets shorter. [Groups](groups.md) stay together, see below. If one of them cannot move, because something else is in its way, the edit is refused and names it.

### With groups

With `push`, a clip that moves and is in another group takes that whole group along: its other clips, sound, captions, layers and keys. The changed clip's own group is not moved as a whole. Of it goes what begins at the clip's old end or later: clips on any track, captions, layers, and groups inside it that any of that is in. When captions of its own group go, later captions outside it make room as well.

**When a group that goes along has captions, every caption that begins with the first of them or later moves by the same time, in a group or in none, and one in a group takes that whole group along.** Only captions of the changed clip's own group keep to the rule above.

The keys of its own group stay where they are.

A clip whose group cannot move, for something that stays in its way or a lock, refuses the edit. All this holds for a held frame too, from the frame on for `pause`, and from the clip's end on when the hold goes past it.

## Speed ramps

```json
{ "op": "set_speed", "clip": "run", "speed": "1/4", "at": 3, "duration": 1 }
{ "op": "set_speed", "clip": "run", "speed": 1, "at": 6, "duration": 1 }
```

With `at` the clip goes over to `speed` from that moment on, and stays at it until its next ramp or its end. `duration` is how long the change takes. Here the clip is slow from 4 to 6 s, and as filmed again from 7 s on.

- **`at` and `duration` are seconds of the timeline** as the edits before this one have left it. A ramp moves nothing before its own `at`. So with the ramps in order of time in one batch, every `at` is a time of the finished film.
- **Without `duration`** it takes half a second, or less where there is no room. The reply says how long it is.
- **The change is smooth.** It begins and ends level, along `3x² - 2x³`. Over it the clip plays as much of its source as at the average of the two speeds.
- **The end of the clip moves,** as it plays the same stretch of its source as before. `push` moves later clips along, as [above](#faster-and-slower). A longer `duration` than what is left of the source allows is refused, and the refusal names the longest.
- **Ramps behind it stay on their place in the source.** They keep how long they last and the speed they go to, and their time on the timeline changes.
- **To change a ramp,** give the same `at` once more. With the speed the clip has before it, the ramp goes. `speed` without `at` gives the whole clip one speed and takes away all its ramps.
- **What it is linked with** goes along, also a sound that begins before or after its picture. All of them have to go at the same speed before.
- **Keys, fades and level changes** stay on the moment of the source they were on. What moves between two keys goes evenly in time between them, and does not get slower with the clip.
- **The pitch follows** the speed all through.
- **All of the clip's sound is resampled,** also where it goes as filmed. That leaves out what is above about 22.8 kHz at 48 kHz, which nobody hears, and those samples are no longer the file's own. Where you need them bit for bit, cut the clip before the ramp and set it on the part behind.

The reply says how long the clip is now, where it ends, and for how many seconds it shows fewer frames than the film has. Frames repeat there: none are made between them, and footage with more frames a second looks better.

Split, trim, join and move such a clip like any other. Both parts of a cut inside a ramp show and sound exactly as the whole did.

Not possible yet: a ramp backwards or through 0, other curves, and `speech_tighten` or `take_out` on a clip with ramps. Tighten first, and set the ramps after.

In the state `speed` is the speed before the first ramp. `ramps` lists for each `at`, in seconds after the clip's start, `duration`, `to` and `from`, the place in the source where it begins. After a cut a part keeps the ramps outside it too, so `at` can lie below 0 or behind the clip's end. An export for other editors has the average speed as a time warp, and says so. A project with a ramp needs contract 0.61.0.

## Backwards

```json
{ "op": "set_speed", "clip": "talk", "speed": -1 }
```

Below 0 the clip goes from the end of what it plays to the beginning: at -1 every sample in the opposite order and the frames the other way round, at -2 twice as fast. In a file whose times are rounded, as to thousandths of a second in MKV and WebM, one frame may show a moment longer or shorter than it did forwards. `source_in` in the state is then where it starts, at the end. At -1 the pitch stays. Keys and level changes stay on their moment, so they come in the opposite order too; fades stay at the clip's start and end. Speed 1 makes it the clip it was. A `hold` jumps at the same picture. The easings `back` and `spring` are not played in reverse: they run past the key they now come to. A `cubic_bezier` that would lie outside what one may be the other way round is refused.

Files are read forwards, so a stretch of frames is read at once and shown from its end. In a file with few key frames that means going through parts of it several times: an export takes longer. A live preview shows such a clip from small copies while it plays, softer than it is, and sharp when it stops.

## Frames

Every frame shows the source frame of its own time: at speed 2 every other one, at 1/2 each one twice. No frames are made between them.

Trim, split, join and move such a clip like any other; two are joined only at one speed.

## Hold a frame

```json
{ "op": "set_speed", "clip": "talk", "speed": 0, "at": 12, "duration": 2 }
```

The frame that shows at `at`, in seconds of the timeline, stays on screen for `duration` seconds. `at` can be anywhere in the clip, and at its end, where the last frame is held.

`sound` says what the sound of the clip does meanwhile:

| `sound` | |
| --- | --- |
| `on` | The default. The sound goes on under the held frame, and the picture is back in step with it after. Nothing moves. At the end of a clip the sound runs on as far as its file and the next clip on its track allow. |
| `pause` | The sound waits. What is behind the frame moves by `duration`, picture and sound, and there is silence meanwhile. |

For sound that ends at the frame, use `pause` and remove the sound behind it.

**When there is no room,** because a later clip is in the way, nothing changes, and the refusal says how much is missing. With `push: true` the later clips on those tracks move along, together with what they are linked with. Clips on other tracks, layers and captions stay where they are unless they are [in a group](#with-groups) that has to move, or are captions behind those of such a group; a note says how many captions are no longer over the words they were.

A cut inside a fade of the sound is refused: hold another frame, or shorten the fade with `set_fade` first.

## What it leaves

The clip is cut, and the hold is a clip of its own between the parts: `talk`, `talk-hold`, `talk-after`. It has the transform, effects and mask the clip has at that moment, with keys at the value they had then, and can be trimmed to any length, moved or removed like any other. Each part of the sound is linked with the part of the picture it belongs to. One undo takes all of it back.

In the state a clip has `speed` when it is not the one it was filmed at. The hold has `speed` 0, and `source_in` is the time of its frame. An effect that reads the time and a matte stand still with it. A cuts-only export writes it as a freeze frame, and another speed as a time warp.

A picture holds still already: make its clip longer with `trim_clip`. A project with a clip that has a speed needs contract 0.51.0.
