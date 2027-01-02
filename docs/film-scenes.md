# Scenes of a film

A long film can be made of scenes. Each is a timeline of its own: its clips, sound, captions, layers, groups and moments, from 0 s on. The film shows a scene with a clip, as it shows a file. (A scene in 3D is something else: see [3D scenes](scenes.md).)

What it is good for:

- **Work side by side.** Two agents, or a person and an agent, each in a scene of its own. Neither waits for the other.
- **Undo in one place.** What is taken back in one scene leaves all others as they are.
- **Long films stay quick.** An edit in a scene copies, checks and hashes that scene, not the whole film.
- **Whole parts move.** A scene is moved, trimmed or shown twice by its clip.

## Making and placing one

```json
{ "op": "set_sequence", "id": "opening", "name": "The opening" }
{ "op": "add_clip", "media": "sequence:opening", "stream": "video", "track": 0, "start": 0, "duration": 12, "sound": true }
{ "op": "remove_sequence", "id": "opening" }
```

- `set_sequence` makes a scene, or with a new `name` renames the one there is. It is empty at first.
- Its media is `sequence:` and its id. With `sound: true` a second clip, linked to the first, plays its sound. A scene that has no sound yet goes in as a picture alone, and once it has some, the notes give the clip to add.
- `source_in` and `duration` choose the part of it that shows. `start`, `source_in` and `duration` of such a clip lie on whole frames.
- Two clips can show the same scene. An edit in it shows in both.
- `remove_sequence` is refused while a clip shows it. Take the clip off in the same edit, or [take the scene apart](#taking-one-apart).

## Bringing in a film you have

```json
{ "op": "set_sequence", "id": "talk", "file": "parts/talk.toma" }
{ "op": "add_clip", "media": "sequence:talk", "stream": "video", "track": 0, "start": 12, "duration": 60, "sound": true }
```

With `file` the new scene is a copy of another project as its `main` is now: layers, clips, tracks, transitions, groups, captions and moments. It has the project's name unless you give `name`. The project is only read, and later edits in either don't reach the other.

- It needs the size, frame rate and audio rate of the film. A project with scenes of its own, or with a background picture, is refused.
- What it is made of, without its files, can be 64 MB at most, which is as much as is ever shown at once.
- The videos and sounds it plays stay where they are when they lie in a folder the engine was started with. From anywhere else they are copied first: see [a project from another folder](#a-project-from-another-folder). Pictures, fonts, models, drawings and effects are copied into the film.
- Names keep their meaning. Where the project has another effect, sound or font under a name that the film has too, both are kept, a name in an edit means the film's, and the notes say so.
- An effect that was not made on this computer has to be allowed by the person first, as in any project from elsewhere. Until then the pictures it is in are not drawn. The notes of the edit name such effects.
- The target length is not taken over, and nothing is cut to it. If the project runs past it, the notes say by how much. The level of the whole mix isn't taken over either: if there is one, the notes give the gain for the clip.

The project may be from anybody, so what it says is checked as if each part of it were a new edit. If anything in it is wrong, nothing is brought in, and the message names it.

An app can ask first: `project_fits` with `project`, the film, and `file` says the project's size, rates and length, its `target_duration` if it has one, how much is in it, the level of its whole mix as `master_gain_db` where it isn't 0, which files are `missing`, which `effects_not_allowed` the person has to allow first, and `why` it can't be brought in. Without `why` it can, once the files in `copies` are allowed. It changes neither file.

### A project from another folder

The engine reads what lies in its folders, and no call opens another one. A project from elsewhere gets in on one of two ways:

- **The person picks it** in the app, with "Scene from a project".
- **The agent copies it,** if it can run commands and the person wants that: the project and its footage into the film's folder. Then it imports that footage with `media_import` and gives the copy as `file`.

What an app does for a pick:

1. It puts the picked `.toma` on its engine's [`--file-list`](engine-process.md#single-files) and asks `project_fits`. `copies` lists the footage the film doesn't have: `hash`, `name`, `path`, `bytes`, whether it lies `elsewhere` than in the project's own folder, whether it is on the `network`, and whether it is `allowed` by now. `path` is written out whole. It comes from the project, which can be from anybody, so a file that isn't allowed is not looked at. Only in the project's own folder the engine sees whether a file is there. `room` is how many bytes fit beside the film.
2. It puts the footage on the list too. What lies in the project's own folder belongs to the pick; for the rest it asks the person, with the path. A file that is on the list and still not `allowed` is gone.
3. `footage_copy` with `project`, the film, and `files`, all projects that were picked, copies what is missing into `media` beside the film and links it, as `media_import` does: without a revision. Each file is copied once and has to have the SHA-256 the project gives; one that is there already is used. A project with a fault, such as footage that is gone or another file by now, is left out: `left` names it as `file`, with the `name` of the footage and `why`, and the others go on. The call can be followed and cancelled, and after a cancel, or when the drive is full, nothing of it is left. Run it in an engine beside the one that takes the edits, so that those don't wait.
4. `set_sequence` with `file` makes the scene.
5. The app ends the engine that copied, once the edit has answered, and takes everything off the list again. What a revision of the film uses stays, and the film plays from it. What none uses goes: the files, their links and the folder made for them. `footage_copy` with `undo: true` does that at once. If the engine is stopped by force, the next one that starts does it, going by a record in `copying` in Tomada's local data folder.

A project that an engine reaches only because the app has it open is copied from in the same way, by `set_sequence` itself and only if the edit will be taken: once the app closes the project, a link to its footage would lead nowhere.

On APFS, Btrfs and XFS a copy on the same drive shares its bytes with the original and takes no room of its own.

## Making one of a part of the film

```json
{ "op": "set_sequence", "id": "break", "name": "The break", "clips": ["c4", "c4-sound"], "layers": ["title", "arrow"], "cues": ["q12"] }
{ "op": "set_sequence", "id": "break", "group": "break" }
```

What `clips`, `layers`, `cues` or a `group` name moves into a new scene, and a clip that shows it takes their place, with a second one for its sound. `clip` gives that clip an id; without it, it gets the scene's. Every picture and every sound stays as it was. At soft edges, such as those of a text, a colour value can come out 1 of 255 different, because a scene is drawn on a picture of its own first.

- The scene begins with the first thing in it, on a whole frame, and ends with the last.
- What isn't named stays in the film, also when it is linked to something that goes. The edit's `notes` name such a pair.
- Settings go along: those of groups, of tracks, and the look of the captions.
- A moment goes along with the clip it follows, and with all that hangs on it.

It is refused, with the names, when something would look or sound different: something else is drawn between two things of the scene, a transition or a group with settings would be torn, a sound is turned down under one that stays, a layer without an end would end with the scene. The message says what helps, such as `below_track` for a background that lies under all of it.

## Taking one apart

```json
{ "op": "remove_sequence", "id": "break", "apart": true }
```

What is in the scene takes the place of the clip that shows it, in a group with the scene's name. An id that the film has already gets a number. The layers of a graph get it together, `g-2-curve` and `g-2-axes`, and it stays a graph that `set_plot` can change. If the clip shows only a part of the scene, the rest is cut off.

It is refused when the scene is shown twice or not at all, when what is cut off can't be cut without a change, such as the start of a layer with keys, when a fade on the scene's sound would have to be shared by several clips, and when its captions look different from the film's.

## Working in one

Give `sequence`, its id, to `edit_apply`, `edit_undo`, `edit_redo`, `render_png`, `render_sheet`, `render_range`, `render_audio`, `audio_measure`, `layer_inspect`, `timeline_inspect`, `transcribe`, `captions_make`, `speech_tighten` or `matte_make`. The scene is then all there is: times count from its start, and ids are its own, so two scenes can each have a `title`. Without `sequence` the same calls are for the film.

`transcribe`, `captions_make` and `speech_tighten` for the film are for what lies in the film itself, and their `summary` names the scenes that are heard in it. Captions made in a scene belong to it and are drawn wherever the film shows it.

A lock on the clip of a scene, by its track or a group, holds what is in the scene too: edits, `edit_undo` and `edit_redo` with that `sequence` are refused, and the message names the lock. When a clip that is not locked shows the scene as well, they go through.

The size, the frame rate, the audio rate, the name, the target length and the level of the whole mix belong to the film. In a scene they are refused.

A scene looks and sounds in the film as it does alone. It lies on the track of its clip: over what is on lower tracks, under what is on higher ones and under the film's own layers.

## Which revision an edit goes on

Every edit still names `expected_revision`. It is accepted on a later one if nothing in between can matter to it:

| Your edit is | It goes through although somebody edited |
| --- | --- |
| in a scene | another scene, or the film's own clips and layers |
| on the film's own clips and layers | a scene |
| on what scenes share or depend on: size, rates, background, tracks, captions of the film, transitions, moments, a new file for a clip | nothing: `stale_revision`, as ever |

Two edits in the same scene, or two on the film itself, are never put on top of each other unseen. The message names the revision that is in the way, and the notes of an edit that did go through name what came in between. In a film without scenes nothing changes.

`edit_undo` with `sequence` takes back the last edit in that scene, and `edit_redo` makes it again. Without `sequence` they work on the newest edit of all.

## Making room

`shift_from` moves everything that begins at `at` or later by `by` seconds: clips on every track, layers, captions and moments. In the same edit as the clip that needs the room it is one step.

```json
{ "op": "shift_from", "at": 629, "by": 18 }
```

With `by` below 0 it closes a hole. Shorten what was there first.

What belongs together goes by its earliest start: linked clips, whole groups, a moment with the clip it follows, and what hangs on a moment. A caption goes with its voice. That is the clip it lies over longest, looked for first on the track the captions were made from, then on tracks for `voiceover` or `dialogue`, then on any that is not for `music` or `effects`. A caption over none of them goes by its own start.

A clip that lies across `at` stays, and `stayed` in the reply names it. The edit is refused, with both named, when something that moves would land on something that stays, when a transition would come apart, or when something that has to move is locked.

## Reading them

`sequences` in `timeline_inspect` lists every scene with its name, length, how many layers, clips, sounds and captions it has, the files it plays and the clips that show it. With `find`, every text that was found names its scene, with the time at which the film shows it.

`project_status` with `detail: "full"` has every scene whole in `state.sequences`, and beside it `scenes`: the `id`, `name` and `hash` of each. The hash changes with anything in the scene or its name, and not with the size and rates, which are the film's. In a long film an app asks for what it needs: with `scenes: ["opening"]` only that one comes whole, with `scenes: []` none. A scene that `scenes` lists and `state` lacks was not asked for; it is still there.

`captions_export` writes the captions of the scenes with those of the film.

## What a scene can't do yet

- Hold another scene.
- Take a speed, a place or size, keys, an effect, a mask, motion blur or a transition on its clip, nor be in a group that has keys or effects. Make such a change inside the scene.
- Have a background picture of its own. Put the picture on the lowest track.
- Be shown without end: each as often as a clip shows it, the scenes of a film can come to 64 MB as they are stored, about 100,000 layers. Above that, films, sheets, previews and caption files are refused, and the message says which scene it is.
- Go to another editor: `timeline_export` refuses a film with scenes.

A film with scenes needs this version of the engine or a later one. An older one says so and leaves the file alone. Films without scenes stay as they were and open in older versions.
