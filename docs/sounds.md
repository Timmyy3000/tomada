# Sounds from recipes, and effects on sound

Impacts, whooshes, rises and heartbeats don't have to come from a file. `set_sound` makes one from a recipe that the project keeps, so it can be changed later: heavier, longer, half a second later. New in contract 0.999.0.

A sound from elsewhere, a recording or one another program made, is imported with `media_import` as before. Both kinds are audio clips and work side by side.

## Making and changing one

```jsonc
{ "op": "set_sound", "id": "hit", "sound": "impact", "track": 2, "start": 3 }                         // makes it
{ "op": "set_sound", "id": "hit", "start": "7/2", "params": { "weight": 0.9 } }                       // later and heavier
{ "op": "set_sound", "id": "up", "sound": "rise", "start": { "moment": "lands" }, "point": "peak" }   // ends on the moment
```

- With a new `id` it needs `sound` and `start`. With the id of a sound it made, only what is given changes. Its level, fades, keys and effects stay.
- `start` takes seconds or a moment, `{ "moment": "lands", "offset": "1/2" }`. A sound that hangs on a moment goes along when the edit moves it. Where another clip is in its way, or it is locked, it stays and a note says so. Moved by hand it stays on its moment, at the distance it then has. `set_sound` with a `start` in seconds takes it off the moment. A moment cannot follow a sound that hangs on one itself.
- `point` puts a named point of the sound at `start` instead of its beginning. It stays there when the sound gets longer, is trimmed at the front or has another speed.
- `duration` is how long the clip is. Left out, it is as long as the sound; one that was never trimmed grows and shrinks with its params, up to the next clip on its track.
- It is an audio clip: `move_clip`, `trim_clip`, `split_clip`, `set_speed`, `set_clip_gain`, `set_fade`, gain keys, ducks, undo.

| Sound | Params | Points |
| --- | --- | --- |
| `impact` | `weight` makes it lower, longer and fuller; `hard` gives its crack more edge | `hit` |
| `whoosh` | `duration`, `bright`, `pan` (1 from left to right, -1 back) | `peak` |
| `rise` | `duration` until the peak, `bright` | `peak` |
| `heartbeat` | `every`, seconds from beat to beat; `deep` | `beat` |

The first use of one copies its file into the project, so a later engine never changes a film that is done.

## A sound of your own

A sound file is JSON in a comment, and no code. `effect_read` with `impact` gives one to start from, `effect_create` stores yours.

```jsonc
/* tomada sound
{
  "name": "thud", "version": "1.0.0", "description": "A dull knock.",
  "length": { "param": "weight", "low": 0.4, "high": 1.2 },
  "points": { "hit": 0 },
  "params": [ { "name": "weight", "min": 0, "max": 1, "default": 0.5 } ],
  "layers": [
    { "source": "sine", "pitch": { "from": 140, "to": 60, "over": 0.1 }, "level": { "attack": 0.002, "decay": 0.4 }, "gain_db": -4 },
    { "source": "noise", "filter": { "type": "low", "at": 900 }, "level": { "attack": 0.001, "decay": 0.08 }, "gain_db": -12 }
  ]
}
*/
```

- Every number can instead go by a param: `{ "param": "weight", "low": .., "high": .. }`, from the param's `min` to its `max`.
- `pitch`, `filter.at` and `pan` can move: `{ "from": .., "to": .., "over": seconds }`. Pitch and filter move by equal steps to the ear.

| Field of a layer | |
| --- | --- |
| `source` | `sine`, `triangle`, `saw` or `noise` |
| `pitch` | Hz, for all but noise |
| `level` | seconds of `attack`, `hold` and `decay`; `decay` is how long it takes to fall by 60 dB |
| `gain_db` | -120 to 12 |
| `filter` | `type` `low`, `high` or `band`, `at` in Hz, `q` 0.5 to 20 |
| `drive` | 0 to 1, distortion |
| `pan` | -1 left to 1 right |
| `start` | seconds into the sound |
| `every` | begins again every so many seconds, for as long as the clip lasts |

A new version is stored with `effect_create` and its `source`; `path` takes a `.wgsl` file, for a sound too.

Limits: 16 layers, 240 seconds of all layers and repeats that sound together, 30 seconds for a sound and for one repeat, at least 0.05 s between repeats and at most 8 of one layer at a time, an hour for one that repeats.

## Effects on a clip's sound

`add_effect` with an audio clip takes `phone`, `filter` (`low_cut`, `high_cut` in Hz) and `room` (`size`). Each has `amount`, 0 to 1, the only param keys can set. They come after the clip's own level and fades and before the level of its track. `room` rings on after the clip has ended, up to the end of the film. At most four on a clip.

A project's own effects for pictures can have the same names. On pictures those are meant, on sound Tomada's.

## The same from anywhere

A sound is worked out at 48 kHz from its own beginning, with additions, multiplications, divisions and square roots alone, so its samples are the same on every machine. Effects remember what came before. They are therefore worked out in blocks of four seconds counted from the clip's start, each with a fixed run-up from silence, long enough for a room to have died away by 90 dB. A player that begins in the middle gets the export's samples.

`media_peaks` and `media_silences` of a sound that repeats reach half a minute, or to the `end_s` you ask for.

## Not yet

EQ with several bands, a compressor and a delay of their own, effects on whole tracks, keys on other params, samples as a source, music on a beat. `effect_test` draws pictures and has none of a sound: measure it with `audio_measure`. A timeline for another editor leaves made sounds out and says so.
