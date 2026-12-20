# Sound levels

Sound in Tomada is a sum of clips. Each audio clip is a whole-sample copy of its source, and all tracks are added into 32-bit float stereo at the timeline's sample rate. This page covers the first edit that is not a cut: changing the level of part of a clip, such as one word. It also covers hearing the result quickly and measuring the loudness of the finished programme.

## Try it

```
cargo build --release
uv run --with numpy python scripts/audio_mix.py --server target/release/tomada-mcp --root out/audio-mix --evidence out/audio-mix
```

`audio_mix.py` generates eight sources, builds a 90-second mix of eight tracks over MCP and changes the level of one word. It shares no code with the engine: it decodes the sources itself, computes the expected mix in numpy and compares every sample with what the engine wrote. It measures loudness and true peak with its own implementation and with FFmpeg's `ebur128`.

`cargo test --test audio_mix` runs a shorter form of the same check through the SDK and through MCP.

## A level change

```json
{ "op": "set_gain", "clip": "voice-2", "start": "288/7", "end": "457/11", "gain_db": -6, "ramp": "1/100" }
```

- Give the interval on the timeline (`start`, `end`) or on the clip (`offset`, `duration`), in exact seconds. It is stored on the clip's own clock, so it stays on the same sound when the clip moves.
- It covers output samples `ceil(start × rate) .. ceil(end × rate)` of that clip, the rule clips follow. `timeline_inspect` and `render_audio` list those samples under `gains`.
- Inside, every sample of the clip is multiplied by `10^(gain_db / 20)`, from -120 to +24 dB. The product is formed in 64-bit floats and rounded to 32.
- With a `ramp` of `r` samples the level moves in a straight line of amplitude: the first sample inside is `1 / (r + 1)` of the way there and the last sample inside is `1 / (r + 1)` from leaving. Both ramps are inside the interval. If the two ramps fill the interval they meet before the level reaches `gain_db`.
- Changes on one clip cannot overlap. Giving an existing `id` replaces that change. `remove_gain` deletes one. Up to 256 per clip.
- A level change is an edit like any other: one revision, undone by `edit_undo`, kept on its branch, replayed from history.

What does not change: every sample of that clip outside the interval, and every sample of every other clip. They are the same bits as before the edit. The tests compare them.

### When the clip is trimmed

`trim_clip` keeps every level change at the same time on the timeline and on the same sound. Trimming the clip's start changes the stored offset of each level change by the same amount, so nothing audible moves. A trim that would cut into a level change, even by one sample, is refused and names it: the engine does not shorten or drop a level change to make a trim fit, because shortening one moves its ramps onto samples that were at full change. Trim up to its edge, or change it with `set_gain` or `remove_gain` first.

`split_clip` gives each level change to the clip it lies in. A level change without a ramp that the cut crosses is divided at the cut, one part in each clip under the same id: the same samples are multiplied by the same level. A level change with a ramp cannot be divided without changing samples, so a cut across one is refused and names it; cut at one of its ends, or change it first. `join_clips` puts the two parts of a divided level change back together as one.

## Fades

```json
{ "op": "set_fade", "clip": "music-1", "fade_in": "1/2", "fade_out": 2 }
```

- `fade_in` is how long the clip takes to come up from silence at its start, `fade_out` how long it takes to go down at its end, in exact seconds. Only the fields given change; 0 removes a fade.
- A fade of `n` whole samples (`floor(seconds × rate)`) is a straight line of amplitude in `n + 1` equal steps. The clip's first sample is at `1 / (n + 1)` of its level and sample `n` is the first at full level. The end mirrors it. No sample of the clip is silenced outright, and no sample outside the fades changes. A fade shorter than one sample changes nothing.
- The two fades must fit in the clip. They may fill it.
- Where a fade and a level change cover the same sample, the two factors are multiplied first and the sample is scaled and rounded once.
- A fade belongs to an edge of its clip. `trim_clip` leaves it the same length at the new edge, and refuses a trim that leaves less room than the two fades need; shorten them with `set_fade` first.
- `split_clip` leaves the fade in with the first clip and the fade out with the second, and puts no fade at the cut, so no sample changes. A cut inside a fade is refused; shorten the fade with `set_fade` first.
- Fades belong to the clip: they move with it in time and from track to track, and undoing `remove_clip` puts the clip back with them (the stored undo is `restore_clip`, which carries the whole clip).
- Clips cannot overlap on one track. A crossfade is a clip fading out on one track under a clip fading in on another.
- The line is linear only. There is no equal-power curve yet, so a crossfade between unrelated sounds dips by up to 3 dB in the middle.

`timeline_inspect` and `render_audio` list the samples under each fade in `fades`.

## Tracks: roles, mute and solo

```json
{ "op": "set_track", "track": 1, "role": "music", "muted": true }
```

- An audio track is a number from 0 to 63. It needs no clips to have settings, and keeps them when its clips go. Only the fields given change.
- `role` says what the track is for: `dialogue`, `voiceover`, `music`, `effects`, or `audio`, which is the default and means nothing in particular. A role is a label. Setting one changes no sample and no pixel.
- A track is heard when it is not muted and either no track is soloed or it is soloed itself. **Mute wins over solo.** Solo on a track with no clips still counts as a solo.
- That holds for every mix: `render_audio`, `audio_measure`, `render_range` and `render_compare`. Naming tracks in a request narrows the mix and never un-mutes one: a muted track that is named gives silence. `silent_tracks` in the result of `render_audio`, `audio_measure` and `render_range` lists the tracks that had a clip in the requested range and were left out; `render_compare` reports only whether the sound differs.
- `timeline_inspect` lists every track that has a clip or a setting, with `heard`.
- A track with nothing set is not stored, so a project that sets nothing is the same project it was before tracks had settings.

## Ducking: music under a voice

```json
{ "op": "set_duck", "track": 1, "by": ["voiceover", "dialogue"], "depth_db": -12, "attack": "1/5", "recovery": "1/2" }
```

A ducking track goes quieter while other tracks play. Give the tracks roles with `set_track` first: the duck names roles, not track numbers.

**A duck is a rule for a whole track, not a mark on one clip.** It answers to every clip on every heard track with a named role, now and after later edits: add a voice clip and the music dips under it with no further step. It cannot be pointed at one chosen clip. To take the music down under a single clip and no other, do not use a duck: put a level change on the music with `set_gain` over that clip's interval, with a ramp. To leave one voice clip out of a duck, it has to sit on a track with a role the duck does not name. `move_clip` with `track` puts it there in one step and keeps its level changes and fades.

- The track ducks under every clip on another audio track whose role is in `by`, as long as that track is heard. Mute the voice, or solo other tracks, and the duck ends with it.
- **It is where those clips sit that counts, not what they sound like.** The engine does not listen to the voice. A pause inside a voice clip still holds the music down; cut the pause out and the music comes up in the gap.
- For each such clip the track falls over the `attack` before the clip's first sample, so it is already down when the voice starts. It stays `depth_db` down while the clip lasts, and comes back over the `recovery` after its last sample. `attack` defaults to 1/5 s and `recovery` to 1/2 s; 0 is a step. Each is at most 10 s.
- An attack or recovery of s seconds is floor(s × rate) samples. The fall and the return are straight lines of amplitude. With the clip on samples `first .. end`, an attack of a samples and a recovery of r, the weight of the duck is
  - (n − (first − a) + 1) / (a + 1) for n in `first − a .. first`: the sample before the clip is one step above the bottom, and the sample at `first − a − 1` is untouched;
  - 1 for n in `first .. end`;
  - (end + r − n) / (r + 1) for n in `end .. end + r`: the sample after the clip is one step up, and the sample at `end + r` is untouched.

  The track is multiplied by 1 + (10^(depth_db/20) − 1) × weight. A fall that would start before the timeline does is cut off there, not moved.
- Only the placement of the other clip is read. Its own fades and level changes do not matter: a voice clip turned all the way down still holds the music down.
- Where several clips reach the same sample the deepest one wins. Ducks do not add up. Two clips closer together than a recovery plus an attack leave the track part of the way down between them.
- A duck is one more factor on each sample of the ducking track's clips, beside their fades and level changes. The sample is multiplied once, by (fade in × fade out) × level change × duck, worked out in that order in 64-bit floats and rounded once. A sample no duck reaches is not touched.
- It depends on the timeline alone. A track rendered alone with `tracks` is ducked exactly as it is in the full mix, so the tracks still add up to the mix.
- `timeline_inspect` lists every duck in `ducks`: the ducking track, the clip it ducks under, that clip's samples, and the samples of the attack and the recovery. `render_audio` lists the ones that reach its range on tracks that are in that mix. To revise the result, move or trim the clips, change the duck with `set_duck`, or put a level change on the music where you want something else.
- `remove_duck` stops a track ducking. Both are edits like any other and undo exactly.

What to watch for:

- Soloing the music alone takes the voice out of what is heard, so the music comes up to full level. To hear the music as the mix has it, render it alone with `tracks` instead.
- Two tracks may duck under each other's roles. Nothing stops it, and each then stays down wherever the other has a clip.
- A duck that names a role no heard track has is kept and does nothing. It shows on the track in `timeline_inspect` and in neither list of ducks.
- With many voice clips close together the music rarely comes back. A shorter recovery, or trimming the clips to the words, brings it up between lines.

## Hearing it

`render_audio` writes a range of the mix as a 32-bit float stereo `.wav`, cut at exact samples.

- `start` and `end` name the first sample at or after each instant. Nothing is widened to frames.
- `tracks` mixes only some tracks.
- `master_gain_db` is one fixed level for the whole mix, default 0. At a fixed level, any range is the same samples as that range of a longer render, and the same range of two revisions can be compared sample for sample.
- Every sample is a function of the timeline and its own position. Nothing carries from one sample to the next, so there is no history, lookahead or tail to account for yet. That will change when filters or compressors arrive.

To preview an edit, render the edited interval with a little on each side.

### Decoded sound is kept

`render_audio` and `audio_measure` keep decoded sound in the cache directory, in pieces of 65,536 samples named by the content of the media file, the decoder and this build. Nothing about a project, a clip or a level is in the name, so no edit makes a piece stale. Each piece carries a hash of its samples and is checked on every read; a damaged one is deleted and decoded again. `clean: true` decodes every source and touches no cache. `sources` in each result says how many clips were read from the cache and how many were decoded.

The mix itself is never cached. It is computed on every call.

`render_range` and `render_compare` still decode their sound on every call.

## Loudness

Loudness is a separate step for the finished programme. It is not part of a preview.

`audio_measure` reports, for a range of the mix at a fixed level:

- `integrated_lufs`: ITU-R BS.1770-4. K-weighting, 400 ms blocks every 100 ms, an absolute gate at -70 LUFS and a relative gate 10 LU under the mean. Absent when no block passes, as for less than 400 ms.
- `true_peak_dbtp`: the highest level between samples, estimated at four times the sample rate.
- `sample_peak_dbfs`: the highest sample.

`render_audio` with `loudness_target` measures the whole programme first, whatever range is asked for, and applies one level to all of it. If that level would put the true peak over `peak_ceiling` (default -1 dBTP), the level is set by the ceiling instead, `limited_by_ceiling` is true and the result is quieter than the target. `normalization` reports the measurement before and after. Nothing is compressed or limited.

### How far to trust the numbers

- Integrated loudness agrees with an independent numpy implementation to better than 0.001 LU on the test programme, and with FFmpeg's meter to its printed 0.1.
- True peak is an estimate. It reads the signal at four points per sample through a 48-tap windowed sinc, flat to about 0.44 of the sample rate. The real signal can be higher between those points and above that frequency. On the test programme, which holds noise up to half the sample rate, exact interpolation reads 0.08 dB above the engine. A steady tone at 0.4 of the sample rate reads up to 0.44 dB low. For ordinary speech and music the gap is smaller, but a ceiling is held by this estimate, not by an exact one. Leave a margin when a delivery specification is strict.
- When the sources were already mixed and limited before import, their loudness and peaks are whatever they were; the engine measures the result and does not know.

## Limits

- Levels, linear fades, mute and solo by track, and ducking by where clips are placed. No fade curves, track levels, buses, equalisers, compressors or limiters. Ducking does not follow the level of the voice: there is no detector, so it cannot tell a pause from a word inside one clip, and it reports nothing about sources that are already mixed.
- A clip's sound must be mono or stereo at the timeline's sample rate. Mono is copied to both sides at full level. There is no resampling.
- Level changes, fades, roles, mute, solo and ducks are not written to the OpenTimelineIO export; the export report lists them as dropped, and every exported track plays. A track note carries both names, such as `audio track 5 (A2)`: the project's track number and the track's name in the exported file.
- A duck cannot be driven by one selected clip. It answers to every clip on tracks with the roles it names. Ducking the tracks marked music under a single chosen voice clip, and saying so when no track is marked music, is planned and not built.
- A piece of sound that is not in the cache is decoded from the start of its file, one FFmpeg process per clip. A preview that misses the cache is slow: a third of a second to two seconds per file in our measurements.
- The whole mix is held in memory. A mix or a measurement is limited to one hour at 48 kHz.
- Rendering a short range at a loudness target costs as much as the whole programme, because the whole programme is mixed and measured on every call.
- The decoder's identity is remembered beside the cache with the program's path, size and time of writing. If FFmpeg's shared libraries are replaced and the program file is not, the engine notices at the next decode, not before.
- Rates other than 48 kHz are measured with the same curve at other coefficients and are tested only in unit tests.
