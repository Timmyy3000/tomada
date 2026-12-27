# Moments

**Contract 0.62.0.** A moment is a name for a time, with what it follows. Keyframes and the start and end of a layer can hang on it, and go along when it moves.

A voice says "explosion". On that word a line of text appears, the picture shakes and the music dips. Then the take is replaced by one with a longer pause, and everything still lands on the word. One undo takes all of it back.

```json
{ "op": "set_moment", "id": "boom", "word": "explosion", "clip": "voice" }
{ "op": "set_layer", "layer": "title", "start": { "moment": "boom" } }
{ "op": "set_keyframes", "clip": "shot", "property": "position", "on": { "moment": "boom" }, "keys": [
  { "at": 0, "value": { "x": 0, "y": 0 } }, { "at": "1/25", "value": { "x": 30, "y": 0 } }, { "at": "2/25", "value": { "x": 0, "y": 0 } }] }
{ "op": "set_keyframes", "clip": "music", "property": "gain", "keys": [
  { "at": { "moment": "boom", "offset": "-1/10" }, "value": 0 }, { "at": { "moment": "boom" }, "value": -12 }] }
```

## What a moment follows

| `set_moment` with | It is |
| --- | --- |
| `word`, and if needed `clip`, `nth` from 0, `edge` | the start of a word, or its end with `"edge": "end"`. [Transcribe](speech.md) the file first |
| `clip` and `source` | a place in the clip's file, in seconds of the file |
| `clip` and `edge` | where the clip starts or ends |
| `at` | a time of the film. It follows nothing |

A word that is said more than once is refused with all its places: say which with `nth`. The same `id` again gives the name to another time, and what hangs on it goes there.

## What hangs on it

Wherever these take a time, `{ "moment": .., "offset": .. }` may stand instead. `offset` is seconds after the moment, below zero before it.

- `at` of a key, in `set_keyframe`, `set_keyframes`, `set_group` and `add_effect`. `on` in `set_keyframes` hangs all its keys at once: each `at` then counts from the moment.
- `start` of a layer, in `set_layer`, `add_text` and `add_vector`.
- `end` of a layer, in the same three, in place of `duration`. New in contract 0.999.0. It takes only a moment: to end at a time, give `duration`.

The state has both: the exact time where it always was, and beside it what it hangs on, as `on` in a key, and `start_on` and `end_on` in a layer. The end is stored as the `duration` it comes to. When a key has both, `on` counts.

**Changed by hand,** with `set_layer` or `move_keyframe`, a time stays on its moment at the new distance. `start_on: null` takes a layer off it, and `end_on: null` its end; it then stays as long as it does now. `duration: null`, to the end of the film, takes the end off too. Keys come off it when `set_keyframes` sets them without `on`. `remove_moment` takes the name away, and everything stays where it is. In one edit with what moves the moment, a start or a sound that is let go of stays where it was before, and a key where it was in its layer or clip. A layer that lets go of its end stays as long as it was: when its start still hangs on a moment and goes with it in that edit, the end goes along. The notes say where it ends when that is not where the moment is by then.

**An end that hangs stays there when only the start changes,** by hand or with a moment of its own: the layer gets longer or shorter. To move the layer whole, give `start` and `duration`; the end then hangs at the new distance. An edit that puts an end where the layer hasn't begun yet is refused.

## When it moves

At the end of every edit each moment is looked for once, and what hangs on it is put where it says, in the same revision. What came of it is stored. Nothing is looked for while a frame is drawn, so a frame is the same in any order and after a restart, and undo brings back exactly what was.

- **Moved, trimmed, split, slower, ramped:** the moment stays on its word or place, wherever that is played now.
- **Cut in two:** the end of a clip goes on being the end of its last part.
- **Another take,** such as with `replace_media`: when no sound of the old file is on the timeline any more, the word is looked for in the clip with the same id, or else in what came to the same track. Of several places it is the one with the same words beside it. A clip that was there before is never taken for the new take, and one that comes in a later edit only when a word right beside it is the same too.
- **A take in pieces:** when the clip the word was in has another file, that is the take, also while other pieces still play the old one.
- **A picture made again:** a place in a clip's file stays at the same second when that clip gets another picture, and the notes say so.
- **Lost:** when the word was cut out, was not found, or fits at several places, the moment stays where it was, with `lost` in the state, and the edit's notes say why. It never guesses. It is found again when an edit brings the word back. A new file that was not transcribed yet is remembered: transcribe it, and the next edit finds the word.
- **Time taken out** with `take_out` or `speech_tighten`: a moment that follows nothing moves up like the layers. When `push` or `move_group` moves everything that hangs on it, it goes along too, if one operation does it.
- **An end that comes to its layer's start or before it:** the layer stays as long as it was, and the notes say so. It still hangs there, and ends on the moment again once that is after the start.
- **Locked:** an edit that would move something in a locked layer, track or group is refused.
- **Played backwards:** keys of a property that all hang on moments stay where they are in the film, with their eases.
- **Keys that go past others** of the same property are put in order, and the notes say so. Two never share one time: the one that hangs steps aside by a millionth of a second.
- **Groups:** a group moved without the voice in it doesn't take its hanging times along; they stay on the moment, and the notes say so.

A key's time is a fraction with a denominator of at most 1,000,000. A finer one is rounded to the nearest.

An engine before 0.62.0 answers `newer_format` to a project that has used moments, and one before 0.999.0 to a project where the end of a layer has hung on one. A project that has used neither is stored as before.

**Not yet:** the start of a clip, captions, and the length of a held frame can't hang on a moment.
