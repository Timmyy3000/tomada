# Sound levels

Sound in Tomada is a sum of clips. Each audio clip is a whole-sample copy of its source, resampled first if the source is at another rate, and all tracks are added into 32-bit float stereo at the timeline's sample rate. This page covers the first edit that is not a cut: changing the level of part of a clip, such as one word. It also covers hearing the result quickly and measuring the loudness of the finished programme.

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

`trim_clip` keeps every level change at the same time on the timeline and on the same sound. Trimming the clip's start changes the stored offset of each level change by the same amount, so nothing audible moves. A trim that cuts into a level change shortens it to the clip, and removes it when nothing of it is left. Its ramps then sit at its new ends, and are shortened if the two no longer fit, so samples near the new edge can change level; the commit's `notes` name each level change and its new interval, and an undo restores it exactly.

`split_clip` gives each level change to the clip it lies in. A level change without a ramp that the cut crosses is divided at the cut, one part in each clip under the same id: the same samples are multiplied by the same level. A level change with a ramp is divided the same way, and each part keeps the shape of the whole: the part stores the seconds of the change that lie outside its clip, `cut_before` and `cut_after`, and its ramps are measured from the whole change's ends, so every sample keeps its level. `timeline_inspect` gives such a part `whole_first_sample` and `whole_end_sample`, the output samples the whole change covers; a whole change leaves them out. `set_gain` on a part makes it a whole change over the part, and undo puts the part back. A trim that cuts into a part puts a ramp at the new edge, as for any level change, with a note; the side it did not touch keeps its `cut_before` or `cut_after`, so the samples there keep their level while what is left of the whole change still holds both ramps. When it does not, the ramps are shortened to half of it, which moves the untouched side's ramp too. `join_clips` puts the two parts of a divided level change back together as one.

## The level of a whole clip

```json
{ "op": "set_clip_gain", "clip": "music-1", "gain_db": -12 }
```

- This is the plain volume of a clip. Every sample of the clip is multiplied by 10^(gain_db / 20); `gain_db` runs from -120 to 24, and 0 puts the clip back to its source level and is not stored.
- It belongs to the clip, not to a stretch of time. `trim_clip` and `move_clip` leave it alone, `split_clip` gives it to both parts, and `join_clips` needs the two parts to have the same level. A level change made with `set_gain` over the whole clip is not the same thing: a trim that cuts into it shortens it.
- It multiplies with the clip's fades, its level changes and its track's duck; a clip at -6 with a level change of -6 over one word plays that word at -12.
- A clip with a level shows `gain_db` in `timeline_inspect` and full `project_status`. It is an edit like any other and undoes exactly.
- A project with a clip level needs contract 0.16.0. An older engine reports `newer_format`.

## A level that moves: keys

```json
{ "op": "set_keyframes", "clip": "music-1", "property": "gain", "keys": [
  { "at": 0, "value": -24 }, { "at": 4, "value": -9, "ease": "smooth" }, { "at": 10, "value": -9 }, { "at": "21/2", "value": -18 } ] }
```

- An audio clip's level can take its values from keys, as the picture's properties do: `set_keyframe`, `move_keyframe`, `remove_keyframe`, `clear_keyframes` and `set_keyframes` with `property: "gain"`. A value is in decibels, from -120 to 24. `at` is seconds from the clip's start. From contract 0.50.0 on.
- The level is held before the first key and after the last. Between two keys it moves in decibels, with the later key's `ease`, so a steady move sounds steady. An ease that runs past its key, such as `spring`, stays between -120 and 24 dB.
- Every sample takes the level at its own instant, `sample / rate`. A key may lie between two samples.
- While a clip has keys, the level of `set_clip_gain` is not used. A commit that puts the first key on a clip with a level, or changes the level under its keys, says so in `notes`. It comes back when the last key is removed.
- Fades, level changes and ducks work on top as before: all the factors of a sample are multiplied, and the sample is rounded once.
- Keys belong to the clip. `move_clip` takes them along, `trim_clip` keeps each on its sound, and `split_clip` leaves both halves every key, so no sample changes; `join_clips` puts them back together. Keys outside the clip still shape the level inside it.
- Playback (`render_pcm_window`), previews and every export mix through one function, so the app plays the samples the export holds.
- The level is worked out with addition, multiplication and division alone, so it is the same bits on every machine.

A word that is too loud is still a job for `set_gain`, and a clean start or end for `set_fade`. Keys are for a level that goes somewhere: a slow build, or a voice that drifts away from the microphone.

## Fades

```json
{ "op": "set_fade", "clip": "music-1", "fade_in": "1/2", "fade_out": 2 }
```

- `fade_in` is how long the clip takes to come up from silence at its start, `fade_out` how long it takes to go down at its end, in exact seconds. Only the fields given change; 0 removes a fade.
- A fade of `n` whole samples (`floor(seconds × rate)`) is a straight line of amplitude in `n + 1` equal steps. The clip's first sample is at `1 / (n + 1)` of its level and sample `n` is the first at full level. The end mirrors it. No sample of the clip is silenced outright, and no sample outside the fades changes. A fade shorter than one sample changes nothing.
- The two fades must fit in the clip. They may fill it.
- Where a fade and a level change cover the same sample, the two factors are multiplied first and the sample is scaled and rounded once.
- A fade belongs to an edge of its clip. `trim_clip` leaves it the same length at the new edge. When the clip gets too short for both, they are shortened, the one at the trimmed edge first, and the commit's `notes` say so.
- `split_clip` leaves the fade in with the first clip and the fade out with the second, and puts no fade at the cut, so no sample changes. A cut inside a fade is refused; shorten the fade with `set_fade` first.
- Fades belong to the clip: they move with it in time and from track to track, and undoing `remove_clip` puts the clip back with them (the stored undo is `restore_clip`, which carries the whole clip).
- Clips cannot overlap on one track. A crossfade is a clip fading out on one track under a clip fading in on another.
- The line is linear only. There is no equal-power curve yet, so a crossfade between unrelated sounds dips by up to 3 dB in the middle.

`timeline_inspect` and `render_audio` list the samples under each fade in `fades`.

## Tracks: roles and mute

```json
{ "op": "set_track", "track": 1, "role": "music", "muted": true }
```

- An audio track is a number from 0 to 63. It needs no clips to have settings, and keeps them when its clips go. Only the fields given change.
- `role` says what the track is for: `dialogue`, `voiceover`, `music`, `effects`, or `audio`, which is the default and means nothing in particular. A role is a label. Setting one changes no sample and no pixel.
- A track is heard when it is not muted.
- That holds for every mix and every export: `render_audio`, `audio_measure`, `render_range` and `render_compare`. Naming tracks in a request narrows the mix and never un-mutes one: a muted track that is named gives silence. `silent_tracks` in the result of `render_audio`, `audio_measure` and `render_range` lists the tracks that had a clip in the requested range and were left out; `render_compare` reports only whether the sound differs.
- `timeline_inspect` lists every track that has a clip or a setting, with `heard`.
- A track with nothing set is not stored, so a project that sets nothing is the same project it was before tracks had settings.

### Track levels and the master level

```json
{ "op": "set_track", "track": 1, "gain_db": -9 }
{ "op": "set_master_gain", "gain_db": -3 }
```

- A track's `gain_db` is its fader: every sample of every clip on the track is multiplied by 10^(gain_db / 20), together with the clip's own level. It runs from -120 to 24; 0 puts the track back and is not stored. It is a setting of the track, like its role, so it stays when clips come and go.
- `set_master_gain` is the master fader, stored in the project. The sum of the heard tracks is multiplied by it once, and the result rounded once. `project_status` carries it as `timeline.master_gain_db` when it is not 0.
- Both are edits like any other and undo exactly. `timeline_inspect` shows a track's level on the track as `gain_db`, when it is not 0.
- Both reach every mix: `render_audio`, `audio_measure`, `render_range`, `render_compare`, and a mix narrowed with `tracks`, where a track keeps its level. A `loudness_target` measures the mix with them and then sets its own level on top.
- The whole chain for one output sample, in 64-bit floats with one rounding per step: each clip sample is scaled once by ((fade in × fade out) × level change × (clip level × track level)) × duck, where the clip level is that of its keys at that sample when it has any; the clips are summed in timeline order; the sum is scaled once by the master level; and `render_audio`'s own `master_gain_db` or loudness level, when there is one, scales that once more. A factor of exactly 1 is skipped, so a project with no levels sounds bit for bit as it did before levels existed.
- A project with a track level or a master level needs contract 0.18.0. An older engine reports `newer_format` rather than play it wrongly.

### Solo is for listening, not stored

Solo is how someone listens to a few tracks alone while editing. It is not part of the project, and it never changes a mix, a render or an export.

- To hear some tracks alone, name them: `render_audio`, `render_range` and `audio_measure` take `tracks`. The app does the same for its previews.
- `set_track` with `"solo": true` is refused. `"solo": false` is accepted only to clear a solo that an older Tomada stored.
- A project saved by an engine older than contract 0.17.0 may hold a solo. It replays as it was written, undo and redo treat it as before, and `timeline_inspect` lists it on the track as `solo: true`, but every track is heard unless it is muted. `timeline_inspect` warns about it, and `timeline_export` names it in its report. Such a project sounds different in this engine than it did in the one that saved it: tracks that the solo left out are now heard.

## Ducking: music under a voice

```json
{ "op": "set_duck", "track": 1, "by": ["voiceover", "dialogue"], "depth_db": -12, "attack": "1/5", "recovery": "1/2" }
```

A ducking track goes quieter while other tracks play. Give the tracks roles with `set_track` first: the duck names roles, not track numbers.

**A duck is a rule for a whole track, not a mark on one clip.** It answers to every clip on every heard track with a named role, now and after later edits: add a voice clip and the music dips under it with no further step. It cannot be pointed at one chosen clip. To take the music down under a single clip and no other, do not use a duck: put a level change on the music with `set_gain` over that clip's interval, with a ramp. To leave one voice clip out of a duck, it has to sit on a track with a role the duck does not name. `move_clip` with `track` puts it there in one step and keeps its level changes and fades.

- The track ducks under every clip on another audio track whose role is in `by`, as long as that track is heard. Mute the voice and the duck ends with it.
- **It is where those clips sit that counts, not what they sound like.** The engine does not listen to the voice. A pause inside a voice clip still holds the music down; cut the pause out and the music comes up in the gap.
- For each such clip the track falls over the `attack` before the clip's first sample, so it is already down when the voice starts. It stays `depth_db` down while the clip lasts, and comes back over the `recovery` after its last sample. `attack` defaults to 1/5 s and `recovery` to 1/2 s; 0 is a step. Each is at most 10 s.
- An attack or recovery of s seconds is floor(s × rate) samples. The fall and the return are straight lines of amplitude. With the clip on samples `first .. end`, an attack of a samples and a recovery of r, the weight of the duck is
  - (n − (first − a) + 1) / (a + 1) for n in `first − a .. first`: the sample before the clip is one step above the bottom, and the sample at `first − a − 1` is untouched;
  - 1 for n in `first .. end`;
  - (end + r − n) / (r + 1) for n in `end .. end + r`: the sample after the clip is one step up, and the sample at `end + r` is untouched.

  The track is multiplied by 1 + (10^(depth_db/20) − 1) × weight. A fall that would start before the timeline does is cut off there, not moved.
- Only the placement of the other clip is read. Its own fades and level changes do not matter: a voice clip turned all the way down still holds the music down.
- Where several clips reach the same sample the deepest one wins. Ducks do not add up. Two clips closer together than a recovery plus an attack leave the track part of the way down between them.
- A duck is one more factor on each sample of the ducking track's clips, beside their fades and level changes. The sample is multiplied once, by (fade in × fade out) × level change × (clip level × track level) × duck, worked out in that order in 64-bit floats and rounded once. A sample no duck reaches is not touched.
- It depends on the timeline alone. A track rendered alone with `tracks` is ducked exactly as it is in the full mix, so the tracks still add up to the mix.
- `timeline_inspect` lists every duck in `ducks`: the ducking track, the clip it ducks under, that clip's samples, and the samples of the attack and the recovery. `render_audio` lists the ones that reach its range on tracks that are in that mix. To revise the result, move or trim the clips, change the duck with `set_duck`, or put a level change on the music where you want something else.
- `remove_duck` stops a track ducking. Both are edits like any other and undo exactly.

What to watch for:

- Two tracks may duck under each other's roles. Nothing stops it, and each then stays down wherever the other has a clip.
- A duck that names a role no heard track has is kept and does nothing. It shows on the track in `timeline_inspect` and in neither list of ducks.
- With many voice clips close together the music rarely comes back. A shorter recovery, or trimming the clips to the words, brings it up between lines.

## Sources at other sample rates

A source whose sound is not at the timeline's rate is resampled when it is decoded. Nothing is asked for: `add_clip` is the same call, and `media_import` reports the file's own `sample_rate` and `channels`.

- **Timing is unchanged.** The resampled sound is treated as a source at the timeline's rate whose sample `n` is the sound `n / rate` seconds after the file's first sample. A clip then copies whole samples of it by the same rule as any clip, so starts, ends, cuts, level changes and fades land on the same output samples whatever the source's rate. `source_first_sample` in `timeline_inspect` and `render_audio` counts these resampled samples.
- **The filter.** A windowed sinc: cut off at 0.95 of the lower of the two Nyquist frequencies, under a Kaiser window (beta 10) reaching 64 zero crossings of the lower rate to each side. That is 128 source samples per output sample going up in rate, and more going down. It is flat to about 0.9 of the lower Nyquist frequency (19.8 kHz from a 44.1 kHz source) and about 100 dB down from that Nyquist frequency on, so going down in rate does not fold high sound back. Each set of weights sums to exactly one, so a steady level is not moved. The tests hold a resampled tone within 90 dB of the tone itself across eight pairs of rates from 8 to 192 kHz, and a tone above the new band under -95 dB.
- **The same bits everywhere.** The filter is the engine's own code and uses no maths library: its sines, window and sums are made from IEEE addition, multiplication, division and square root in a fixed order, which every platform rounds alike. Each output sample depends on its own index alone, so a range of a mix is the same samples as the whole. A test pins the bits of the filter's output, and `scripts/engine_smoke.py` checks a resampled mix against one hash on every platform it runs on.
- **It is recorded.** A clip that is resampled carries `resampler`, the filter's name and version (`"tomada-sinc 1"`). The engine sets it and stores it in the operation, so it is part of the state hash: a project always says how its sound was made, and replay needs no media file to know. A clip at the timeline's rate has no such field, and a project with none hashes and sounds exactly as it did before resampling existed. If the filter ever changes, its version changes with it.
- **It is cached.** Resampled sound is kept in the cache in the same pieces as other decoded sound, under keys that also name the resampler and both rates.

A project with a resampled clip needs contract 0.13.0. An engine at 0.12.0 reports `newer_format`; older ones report the file as corrupt. Neither changes it.

## Hearing it

`render_audio` writes a range of the mix as a 32-bit float stereo `.wav`, cut at exact samples.

- `start` and `end` name the first sample at or after each instant. Nothing is widened to frames.
- `tracks` mixes only some tracks.
- `master_gain_db` is one fixed level for this render, default 0, on top of the project's own master level. At a fixed level, any range is the same samples as that range of a longer render, and the same range of two revisions can be compared sample for sample.
- Every sample is a function of the timeline and its own position. Nothing carries from one sample to the next, so there is no history, lookahead or tail to account for. The limiter of a finished mix looks ahead and holds on; it works on the whole programme at once.

To preview an edit, render the edited interval with a little on each side.

### Sound for a player: `render_pcm_window`

```json
{ "project": "cut.toma", "revision": 12, "start_sample": 30000, "n_samples": 24000, "tracks": [0, 1], "master_gain_db": -1.25 }
```

A player that schedules sound on its own clock asks for the mix a window at a time, with no file.

- The reply holds samples `first_sample .. end_sample` as `pcm`: interleaved left, right 32-bit little-endian floats, 8 bytes a sample, in standard padded base64, with `audio_sha256` over the decoded bytes. `end_sample` is `start_sample + n_samples`, cut at the end of the timeline. The text form of the reply leaves `pcm` out, so the samples travel once.
- They are exactly the samples `render_audio` writes for that range with the same `tracks` and `master_gain_db`: both mix through one function. Windows joined end to end are the mix of their whole range, bit for bit, wherever the cuts fall.
- `revision` is required. Pin one for a playback and ask every window of it from that revision; after an edit, start again from the new one.
- A window holds 1 sample up to one second at the timeline's rate. A start before 0 or at or after the end of the timeline is refused.
- Solo in a player is `tracks`; nothing is written. Decoded sound is kept as for `render_audio`, so the first window over a source that is not yet in the cache waits for it to be decoded. When a window needs several sources decoded, they are decoded side by side.

### Decoding ahead: `audio_prewarm`

```json
{ "project": "cut.toma", "revision": 12, "start_sample": 192000, "n_samples": 144000 }
```

Decodes the sound of a range of a pinned revision into the cache, so the windows of it that follow are read rather than decoded. Nothing is mixed or returned. Call it when a project opens, when a seek settles, and for the seconds ahead of the playhead while playing. A player that keeps its windows coming from warmed sound never waits on a decoder.

- Every heard track, or those in `tracks`. Up to 30 seconds per call; cut at the end of the timeline. The same refusals as a window.
- `sources` says how many clips' sound was already decoded (`reused`) and how many were decoded now (`decoded`). `cached` is false when the workspace has no cache: then nothing is kept.
- The reply has `revision`, `state_hash`, `audio_rate`, `first_sample`, `end_sample`, `cached`, `sources` and `exact`, and `yielded: true` when it stopped early (absent otherwise).
- It works in chunks of 65,536 samples (about 1.4 s at 48 kHz). A `render_pcm_window` sent to the same engine while it runs makes it stop after its current chunk and answer first, with `yielded: true` and `end_sample` at the end of the last chunk it finished; a prewarm that starts while a window is already waiting does one chunk and stops. So a window waits for one chunk at most, never for the whole prewarm. Once the window is answered, send the prewarm again from the `end_sample` it reached. Replies still come in the order of the requests.
- `notifications/cancelled` stops it outright, at its next clip. Give the player its own engine process, so warming and windows never wait behind edits.

**Decoding reads on.** The engine leaves a decoder waiting where the last range of a source ended, for about a second, and a request for sound further on in that source reads on from it rather than starting again. The samples are the same either way: both count every sample the decoder gives from the start of the stream. So playing forward, or warming the range after the last, decodes only what is new.

**A player's deep start begins from a seek.** When a window or a prewarm needs sound more than 8 seconds into a source and no decoder is already going there, the engine seeks to a second before it, lets the decoder settle and drops that second, instead of decoding everything before it (decision 0047). Every later window of that play run reads on from the same decoder, so the windows join with no seam. The reply's `exact` says how the samples were made:

- `true`: exactly the samples `render_audio` writes. Always so for sound within 8 seconds of a source's start, for sound read on from a decoder that started at the start, and for PCM, FLAC and MP3 sources however deep, where a seek gives the same samples.
- `false`: an AAC source was entered from a seek. Where the encoder substituted noise for a band, the noise drawn there is different noise of the same level, since its generator depends on everything decoded before; everywhere else the samples are the same. Levels, fades, ducking, mutes and timing are identical.

`render_audio`, `audio_measure`, `render_range` and every export always decode from the start of each source and are exact. Sound started from a seek is never kept in the cache.

### Decoded sound is kept

`render_audio`, `audio_measure`, `render_pcm_window` and `audio_prewarm` keep decoded sound in the cache directory, in pieces of 65,536 samples named by the content of the media file, the decoder and this build. Nothing about a project, a clip or a level is in the name, so no edit makes a piece stale. Each piece carries a hash of its samples and is checked on every read; a damaged one is deleted and decoded again. `clean: true` decodes every source and touches no cache. `sources` in each result says how many clips were read from the cache and how many were decoded.

The mix itself is never cached. It is computed on every call.

`render_range` and `render_compare` still decode their sound on every call.

## Check pacing and repeated sound cues

Use `set_track` to label separate sound effects as `effects`. Include the start of each clip and several repetitions in the range.

```json
{"name":"audio_measure","arguments":{"project":"film.toma","start":0,"end":8,"timing":true}}
```

The SDK call is `Workspace::audio_review(project, &options, false, true)`. Set both flags to true for speech and timing in one mix. Timing uses existing millisecond peaks. It requires no picture render or additional audio decode.

- Read `entrances` even on a silent timeline. A two-frame clip at 30 fps lasts about 67 ms. `gap_ms` is the spacing between successive starts, regardless of how long clips overlap. Simultaneous starts count as one moment. Durations cover the whole scheduled clip or layer, even outside the range.
- Compare `attacks` with those starts. A null `picture_ms` means no unambiguous partner. `picture_minus_sound_ms` gives the minimum, median and maximum across pairs. Positive means the picture comes later. A consistent lead or lag may be intentional.
- `review` names changes worth checking. For example, if the usual offset is −30 ms and `picture_shift_ms` is −150, the sound now arrives 180 ms after the picture. To restore that rhythm with the picture fixed, move the effect clip 150 ms earlier from its existing start. Keep its leading silence. Recheck the same range and compare coverage.
- `insufficient_pattern` means no pair could be checked against a baseline. `partial_coverage` means some moments or attacks went unpaired. `measured` means the checked pairs stayed below the alert threshold. Always read `checked_pairs` alongside `paired`, `picture_moments` and `effect_attacks`. None of these statuses proves sync.

The report lists the first 32 entrances and 32 attacks and up to 10 changes. Narrow the range when a `more_*` count is positive. Pairing uses the entire requested range. For simultaneous starts, a change names the first ID in sorted order. Inspect the other layers at that frame too.

**Limits.** Video clip and timed layer starts are scheduled events. A split, fade or covered layer may produce no visible change. Hidden tracks and hidden layers are skipped. The check cannot see motion within a shot, identify music beats, or distinguish a whoosh's start from its intended impact. Each selected effects clip starting in range contributes at most one attack. After gain, the first millisecond peak reaching 0.015 full scale starts a 60 ms search for the first crossing of half the local peak.

**Check fast sequences by hand before moving a clip.** If pictures arrive every 200 ms and each click is 150 ms late, the next picture is just 50 ms away. That can reverse the apparent direction of the offset. Inspect unmatched edges, especially when an offset approaches half the spacing. Stacked effects such as a click and whoosh less than 40 ms apart can also go unpaired.

The experimental matcher requires mutual nearest neighbours within 210 ms with at least 40 ms separation from the next candidate in each direction. It compares each pair with the median of 3–8 preceding consecutive pairs using the same media and source start. Unpaired events, a different sound or a deviation greater than 35 ms or one frame (whichever is larger) reset the history. A change of at least 80 ms is flagged before reset. Smaller shifts and gradual drift may appear only in the raw offsets.

## Check speech against the background

Label separate audio tracks with `set_track`. Use `dialogue` or `voiceover` for voices and `music` or `effects` for the background. Ask for the additional check over MCP with

```json
{"name":"audio_measure","arguments":{"project":"film.toma","start":2,"end":8,"speech":true}}
```

The Rust SDK equivalent is `Workspace::audio_measure_speech`. Omitting `speech` keeps the usual measurement and reply. The check runs locally while mixing, after clip and track levels, fades and ducking. It uses no transcription, model or second decode.

Read `speech.status` before acting.

- `review` means the background was louder for a sustained stretch. Inspect `passages` for timeline seconds, the worst window's start, its `margin_lu` (voice minus background) and the clips active there. A value of −6 means the voice was 6 LU below the background. Up to four clips per side are listed by peak within 20 dB of that side's highest peak. A listed clip was active and may be unrelated to the problem.
- `measured` means no sustained stretch met the rule. A single loud hit can still make `minimum_margin_lu` negative.
- `unknown` means there was insufficient evidence. Read `note`. Use separate sources if speech and music are baked into the same file. Check for missing roles, muted tracks and short or quiet ranges. A role is a label, so the engine cannot detect an incorrectly labelled premix.

Check `timeline_inspect` for voice fades and gain changes at the flagged time first. If the voice level dropped unexpectedly, restore it. Lowering the music alone can clear the warning while leaving both tracks too quiet. If the music is too loud, try a short `set_gain` with a ramp. Recheck the same range and selection after editing. The meter estimates level competition. It cannot tell which words were understood, recognise speech in noise, or separate simultaneous speakers.

**How the experimental check works.** The two stereo sums are K-weighted separately. In each 400 ms window, stepped every 100 ms from the requested start, at least three 100 ms intervals must have both active voice and background. Source activity uses the louder of a fixed energy floor (−42 dB) and a threshold 25 dB below the 80th percentile of above-floor intervals in that voice clip in the range. A quiet source boosted above the fixed floor can also qualify. This heuristic may include noisy rooms or miss soft phrases. It requires both mixed signals above a −70 dB energy floor. Common master gain cancels from the ratio. An alert requires a negative combined margin and at least three intervals with louder background. Adjacent or overlapping alerts merge. The eight worst passages appear in timeline order, with `more_passages` counting the rest.

`windows` counts complete windows, `compared` those with enough overlap, and `low_voice_windows` those excluded because the mixed voice was very low despite source activity and background. A `tracks` filter limits the check to `selected_tracks`. Narrowing a range can change the activity reference and window alignment.

## Loudness

Loudness is a separate step for the finished programme. It is not part of a preview.

`audio_measure` reports, for a range of the mix at a fixed level:

- `integrated_lufs`: ITU-R BS.1770-4. K-weighting, 400 ms blocks every 100 ms, an absolute gate at -70 LUFS and a relative gate 10 LU under the mean. Absent when no block passes, as for less than 400 ms.
- `true_peak_dbtp`: the highest level between samples, estimated at four times the sample rate.
- `sample_peak_dbfs`: the highest sample.

It also says when and who, from contract 0.50.0 on:

```json
"peaks": [{ "at": "7", "true_peak_dbtp": 7.52, "clips": [{ "clip": "hit", "track": 2, "peak_dbfs": 3.85 }, { "clip": "voice", "track": 0, "peak_dbfs": -14.51 }] }],
"quiet": [["41/2", "43/2"]],
"clips": [{ "clip": "hit", "track": 2, "at": "7", "offset": "0", "peak_dbfs": 3.85 }]
```

- `peaks`: the loudest moments, the loudest first, at most five and half a second or more apart. `clips` are what each is made of: the highest sample of each clip within about a millisecond, as it goes into the mix, for at most four clips and none more than 20 dB under the loudest. Clips can add up to more than any one of them, or cancel in part.
- `quiet`: stretches of half a second or more with no sample over -40 dBFS, as `[start, end]`: the longest ten, in order of time, and `more_quiet` counts the rest.
- `clips`: each clip's own loudest moment in the range, the loudest first, at most twenty, and `more_clips` counts the rest. `at` is on the timeline, `offset` on the clip, as `set_gain` takes it.
- Times are exact seconds, taken down to the millisecond. Levels here are rounded to 0.01 dB. A clip's level is its highest sample there and not a true peak, so for a sharp sound, as here, it reads lower than the peak.

`render_audio` with `loudness_target` measures the whole programme first, whatever range is asked for, and applies one level to all of it. If that level would put the true peak over `peak_ceiling` (default -1 dBTP), the level is set by the ceiling instead, `limited_by_ceiling` is true and the result is quieter than the target. `normalization` reports the measurement before and after. Nothing is compressed or limited unless `limiter` is asked for.

`render_range` takes the same `loudness_target`, `peak_ceiling` and `limiter`, so the finished film has the sound `render_audio` gives, to the sample, for the whole film and for any part of it. The numbers are of the sound before it is encoded. `warnings` says so for an `.mp4`: AAC changes the samples and can put a peak a few tenths of a decibel over the ceiling: ask for `peak_ceiling` -1.5 or -2 where that matters.

### The limiter: a few loud moments in the way

```json
{ "project": "cut.toma", "output": "film.mp4", "loudness_target": -14, "limiter": true }
```

One pop or one shout can hold a whole mix down, because one level has to keep every peak under the ceiling. With `limiter: true` the level goes to where the target needs it, and only the moments that would pass the ceiling are taken down.

`normalization` then holds, beside the measurement before and after:

```json
"limiter": {
  "reached": true,
  "max_reduction_db": 7.95,
  "limited_s": 0.33,
  "places": [
    { "at": "7", "reduction_db": 7.95, "clips": [{ "clip": "hit", "track": 2, "peak_dbfs": 3.85 }, { "clip": "voice", "track": 0, "peak_dbfs": -14.51 }] },
    { "at": "7001/500", "reduction_db": 2.65, "clips": [{ "clip": "voice", "track": 0, "peak_dbfs": 2.0 }] }
  ]
}
```

- `reached`: the result is within 0.1 LU of the target.
- `max_reduction_db`: how far the loudest moment was taken down. `limited_s`: how many seconds were taken down by 1 dB or more.
- `places`: the moments taken down furthest in the whole programme, the worst first, at most five and half a second or more apart. `at` is in timeline seconds, to the millisecond, and `clips` the clips that make up the peak, as in `audio_measure`, at their level before the mix was brought to its loudness.
- `note`: only when the target is not reached. It says how many LU are missing, which moment is in the way and what to do about it. Without `limiter` the note is in `normalization` itself.

How it works:

- Peaks are read at four points per sample, as `true_peak_dbtp` is. The level goes down over the 5 ms before a peak, in a smooth curve, and is all the way down when the peak comes. It is held for 10 ms and then comes back, quickly at first: after a peak 8 dB over it takes about 0.4 s to be all the way back. Both sides of the stereo picture move together.
- A sample with no such peak near it is the mix at one level, rounded once.
- The true peak of what was made is measured, and the peaks are held a hair lower until it is at or under `peak_ceiling`.
- It takes a moment down by at most about 12 dB, and by at most about 4 dB on average over 400 ms; the last pass, which makes sure of the ceiling, can go a little over. Past that the limiter would be heard itself: a hole after a pop, or a voice pressed flat. When the target needs more, the result is the loudest mix that keeps to both, `reached` is false and `limited_by_ceiling` is true. These two bounds are a judgement, and have not been checked by ear on many kinds of sound.
- The whole programme is mixed and limited whatever range is asked for, so a range has the same samples as that range of the whole. At one level the limiter gives the same samples on every machine, since it uses no maths library. The level itself is searched for by measuring loudness, which does use one: it is rounded to a hundredth of a decibel, so machines almost always agree on it, and a rare one can land a hundredth beside.
- It is an option of the call and not part of the project. `render_pcm_window`, and so the app's playback, plays the mix without it.

A clip that holds a sample which is infinite or not a number has no loudness, and neither has a mix with it: `loudness_target` and `audio_measure` refuse it and name the clip and the time.

A long mix is measured and limited in blocks, so an hour takes no more memory than a minute. It waits meanwhile in a scratch file beside the output (for `audio_measure`, in the system's folder for temporary files), 8 bytes a sample: 1.4 GB for an hour at 48 kHz. A range of `render_audio` and `audio_measure` can be 518,400,000 samples long, 3 hours at 48 kHz.

### How far to trust the numbers

- Integrated loudness agrees with an independent numpy implementation to better than 0.001 LU on the test programme, and with FFmpeg's meter to its printed 0.1.
- True peak is an estimate. It reads the signal at four points per sample through a 48-tap windowed sinc, flat to about 0.44 of the sample rate. The real signal can be higher between those points and above that frequency. On the test programme, which holds noise up to half the sample rate, exact interpolation reads 0.08 dB above the engine. A steady tone at 0.4 of the sample rate reads up to 0.44 dB low. For ordinary speech and music the gap is smaller, but a ceiling is held by this estimate, not by an exact one. Leave a margin when a delivery specification is strict.
- When the sources were already mixed and limited before import, their loudness and peaks are whatever they were; the engine measures the result and does not know.

## Limits

- Levels of clips, of parts of clips and by keys, linear fades, mute by track, and ducking by where clips are placed. No fade curves, buses, equalisers or compressors, and no limiter but the one for the finished mix. Ducking does not follow the level of the voice: there is no detector, so it cannot tell a pause from a word inside one clip, and it reports nothing about sources that are already mixed.
- A clip's sound must be mono or stereo. Mono is copied to both sides at full level. A file with more channels, such as 5.1, is refused when a clip of its sound is placed: there is no downmix, so make a stereo copy and import that. Its picture can still be used.
- Sources between 8 and 192 kHz are resampled; others are refused unless they are at the timeline's rate. The resampler is one fixed filter with no quality setting, and it rings for about 1.5 ms either side of a click, as any filter this sharp does. A pair of rates with no small ratio between them, such as 47,999 to 48,000 Hz, is slow to resample: about a second for each second of sound, once, until the cache holds it.
- Level changes, clip and track levels, level keys, the master level, fades, roles, mute and ducks are not written to the OpenTimelineIO export; the export report lists them as dropped, and every exported track plays. A track note carries both names, such as `audio track 5 (A2)`: the project's track number and the track's name in the exported file.
- A duck cannot be driven by one selected clip. It answers to every clip on tracks with the roles it names. Ducking the tracks marked music under a single chosen voice clip, and saying so when no track is marked music, is planned and not built.
- A piece of sound that is not in the cache is decoded from the start of its file, one FFmpeg process per clip. A preview that misses the cache is slow: a third of a second to two seconds per file in our measurements.
- The whole mix is held in memory. A mix or a measurement is limited to one hour at 48 kHz.
- Rendering a short range at a loudness target costs as much as the whole programme, because the whole programme is mixed and measured on every call.
- The decoder's identity is remembered beside the cache with the program's path, size and time of writing. If FFmpeg's shared libraries are replaced and the program file is not, the engine notices at the next decode, not before.
- Rates other than 48 kHz are measured with the same curve at other coefficients and are tested only in unit tests.
