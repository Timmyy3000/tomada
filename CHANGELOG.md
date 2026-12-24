# Changelog

## Unreleased, with contract 0.54.0

- **A part of a film fades as one picture.** A group's opacity keys are of all of it together, clips included: nothing in it shows through anything else any more. In an older film that changes a frame only where layers of a faded group overlap.
- **An effect on a group.** `add_effect` takes `group`: blur, colour or a look of your own on a part of the film, titles and all.
- A group's keys move, scale and turn its clips too.
- Contract 0.54.0. An older engine answers `newer_format` for a project with keys on a group that has clips, or an effect on a group.

## Unreleased, with contract 0.52.0

- **A part of a film moves as one.** `group_range` puts everything between two times in a group: clips, their sound, captions, titles. `move_group` then moves all of it, to the exact time. What lies there only in part is left out, and the reply says so first; `split` cuts the clips there. A group can also be made of a selection, by ids. See [groups](docs/groups.md).
- Such a group is hidden, with its sound silent, locked, trimmed, renamed, taken apart and removed like one of layers.
- `move_group` and `set_speed` with `push` move what comes later along, whole parts with their captions and titles.
- Contract 0.52.0. An older engine answers `newer_format` for a project with clips or captions in a group.

## Unreleased, with contract 0.51.0

- **Faster, slower and backwards.** `set_speed` plays a clip with its sound at any speed from 1/100 to 100, backwards below 0, or makes it last exactly as long as you say. The pitch follows, as from a tape. See [speed](docs/speed.md).
- **Freeze a frame.** `set_speed` with `speed` 0 holds a frame of a clip for as long as you say, from its middle or its end. The sound goes on under it, or waits. See [speed](docs/speed.md).
- Contract 0.51.0. An older engine answers `newer_format` for a project with a clip that has a speed or holds a frame.

## Unreleased

- **A soft background without the person in it.** `background_blur` on a mask shows what it hides after all, blurred as if the person were not there: no dark glow round them. One clip, one matte, one number, which takes keys for a focus pull. With `background_only` it goes under words that stand behind the person. See [masks](docs/masks.md).
- **No rim of the old room round a cutout.** `clean_edge` gives the part see-through edge of a mask the person's own colour, and makes soft hair of the steps of a coarse matte. `matte_make` asks for it in the mask it returns; a mask set before stays as it was.
- **Picture and sound as one.** `add_clip` with `sound` places a file's picture and its sound, linked: moving, trimming, splitting, joining or removing one does it to both, in one step. `alone` changes one, `link_clips` links and separates. See [linked clips](docs/linked-clips.md).
- **An overlay with its sound, from one file.** A video with transparency, such as ProRes 4444 or VP9 in WebM, is drawn with it: over the tracks below, in frames, the live preview and exports. It took a file for the picture, one for the mask and one for the sound. A clip an older version added stays the rectangle it was: add it again to change that. See [videos with transparency](docs/pictures.md#videos-with-transparency).
- `history_list` names the fields a step changed, such as `update_text subtitle (color, size_px, y)`, of steps with a label and of undos too.
- `colour_adjust` takes a `temperature` from -3 to 3, three times as warm or cool as before. Every value up to 1 looks as it did.
- `add_text` and `update_text` take a font by name, such as `DM Sans 700`: a bundled one, without `asset_import`, or one the project has.
- Every operation on one clip or layer takes `id` for it, also `set_layer`, `set_clip_gain`, `set_transform` and those of keyframes.
- Ask your agent for a film at -14 LUFS and get it, even when a few loud moments stand in the way. A limiter takes down only those moments, and the reply says where they are and by how much.
- When a mix is too loud, your agent now sees which sound is to blame and when.
- A sound's level can follow keyframes: ask your agent for a slow build, or for music that sinks away.
- **Captions in your colours.** `set_caption_style` takes `color`, `outline_color` and `outline_width`, for all captions or for one. The outline lies behind the letters and has round corners. See [captions](docs/captions.md).
- Move several captions in one edit, in any order. They may overlap between two operations of one `edit_apply`, and only its result is judged. If two still overlap at the end, the refusal names both and their times.
- Contract 0.50.0. An older engine answers `newer_format` for a project with linked clips, a video with transparency, a mask with `background_blur`, `background_only` or `clean_edge`, level keyframes on a sound, or captions with a colour or an outline. So it may for one whose captions overlapped on the way through an edit.

## 0.4.2 (23 December 2026)

The newest Codex works in the Agent panel, and Tomada can tell you when there's a new version.

- Use Codex 0.178, 0.179 or 0.180. Before, only 0.179 worked.
- Codex can no longer search the web from the **Agent** panel. It could before, without asking you.
- Open **Settings > About** to check for updates. Tomada also looks once a day, unless you turn that off.
- Ask a small model for new wording and it no longer leaves part of the old text behind in our tests.

Read the [release notes](docs/releases/v0.4.2.md) for how to update and the known limits.

## 0.4.1 (23 December 2026)

See what your agent changes as it works on your film.

- Edits light up on the timeline. Point at the edit count in chat to see them again.
- Turn on **Follow** to move along the timeline with your agent.
- Playback starts sooner after you open a film.
- Ask for a number that counts up or words that appear on the beat, all in one text layer. Change the numbers in **Properties** and drag each word to its moment on the timeline.
- Drag a clip and see which track its sound will land on. A voice stays with other voices.
- Split or trim a picture clip and its effect keeps going. You can also mask it with a video.
- Photos no longer flash black when you scrub or play with **Live preview** off.

**Keep a copy of your project.** 0.4.0 can't open a project once you add a counting number or timed words, split a picture clip, trim its start or mask it with a video.

Read the [release notes](docs/releases/v0.4.1.md) for how to update and the known limits.

## 0.4.0 (23 December 2026)

Start anywhere in a film and see the text, graphics and effects play straight away.

- The picture follows as you drag the playhead.
- Open **History** to see your edits and your agent's. Go back to any step without losing the ones that came after it.
- Drop a PNG, JPEG or WebP into **Media**. Put it on the timeline as a clip, with its transparency.
- Move, trim, hide, lock or delete a group your agent made. Drag a word inside it even while the group moves.
- Your agent can see a picture in the reply, check several frames on one sheet and see where an edit put each layer.
- Ask for a shape drawn from a path, a glow, a soft shadow or a wipe that reveals the next shot in blocks.
- The log shows when an export started and ended and how long it took.
- Live preview uses more memory. You can turn it off in **Settings > General**.

**Keep a copy of your project.** Once you use the new project features, 0.3.1 can't open it again.

Read the [release notes](docs/releases/v0.4.0.md) for how to update and the known limits.

## 0.3.1 (23 December 2026)

You can point your agent at more of the timeline, and Space plays again after you type.

- While you pick something for your agent, choose a group, a word, a graphic, a caption or a whole row, not only a clip.
- Press the playhead, the timeline or the viewer to leave a text field. Space then plays, and what you typed stays.
- The moving mark is back in the Agent panel while your agent works.
- Models show their maker's icon and a normal name, such as Opus 5.6.
- If your screen flickers or goes black while a film plays, update your graphics driver first. **Play video without the graphics card** in **Settings > General** may help too.
- Tomada keeps a small log on your PC of what the preview and the engine did. It never holds file names or words from your projects.

Read the [release notes](docs/releases/v0.3.1.md) for how to update and the known limits.

## 0.3.0 (23 December 2026)

Tomada has a new look, from the icon on your desktop to the clips on the timeline. Your 0.2.0 projects open as before. While Tomada is in alpha, what we release is called Nightly.

- Home shows your last project large, with the other recent projects underneath.
- Slim track heads leave more room for clips. Use the eye to hide a picture track or the speaker to mute a sound track.
- Open the mixer in the timeline. Each sound track has its level control beside it.
- Point at a sound clip or select it to see its volume line.
- Read headings, lists, tables and code in the Agent panel. Links show where they lead.
- Open Settings in its own window. Connect Claude Code or Codex under **Agent** and find the version under **About**.
- Choose light or dark and a colour theme. If you never chose a theme, Tomada opens in dark Neutral.
- Export shows progress on a small card. When it finishes, you can carry on typing where you were.
- Menus, dialogs and buttons move a little as they open or answer a press. When your agent finishes, what it changed on the timeline glows once. If Windows is set to show fewer animations, movement is off.
- Playing no longer flashes black when a prepared picture takes over.
- On a large project on our test PC, dragging and scrolling sideways take about half as long as before.
- The installer is larger than before, about 157 MB. We chose faster builds over a smaller download.

Read the [release notes](docs/releases/v0.3.0.md) for how to update and the known limits.

## 0.2.0 (22 December 2026)

Text and graphics now have their own rows on the timeline. Ask your agent to make a title, then pick out a single word and edit it by hand.

- Click a word, shape or clip in the picture to select it on the timeline, or the other way round. Open groups to see individual words.
- Move, resize, turn, fade, trim or delete text and graphics. Retype a word or change its colour. Tomada saves what you've typed before it closes.
- Make rows taller or shorter. Hide and lock settings stay with the project and apply to agent edits and exports.
- Ask your agent to animate text and graphics, move words behind a clip or make a film entirely from graphics.
- Ask for effects on clips and text that change over time, or adjust exposure, white balance, contrast and saturation through your agent.
- Ask your agent to show a shot through a moving shape or cut a person out of a video. Cutouts run on your PC. Check fine edges such as hair.
- Your agent can group items to edit them together. The groups shown on the timeline can differ from the agent's.
- The preview shows text, graphics, effects, masks and cutouts. It keeps the last picture on screen while the next one is being prepared.
- Open a project from any folder, including by double-clicking a `.toma` file. Exports go beside it. Cancelling **Open project** leaves your current project open.
- Tomada asks before using files outside the project folder or someone else's effects. It lists network files separately with the computer each would contact.
- HD `.mp4` exports no longer show skin too red in players. Curved shapes no longer leave thin bright lines.
- Demanding scenes export in about half the time on our test PC.
- The Media list handles thousands of files. Tomada draws single frames faster when many clips are on screen.

Films with lots of graphics or effects still don't play smoothly the first time. **Keep a copy of your project before using the new features.** Once you use them, 0.1.2 can't open it again.

Read the [release notes](docs/releases/v0.2.0.md) for how to update and the known limits.

## 0.1.2 (22 December 2026)

Undo no longer takes away work from before you opened the project, and what you undo can be brought back after a new edit.

- Undo and Redo cover what happened since you opened the project, your edits and the agent's. Undo stops where the project was when you opened it, and says so. Before, one press too many could take back an agent's whole edit from before that.
- When Undo takes back something the agent made, or a lot at once, the status says what left and how much, with Redo beside it.
- Muting an empty track, or changing its other settings, no longer ends Redo.
- When a new edit does end Redo, the status and the Edit menu offer **Bring back what you undid**. It also works after you close and reopen the project.
- A change that only the app holds, such as hiding a video track, no longer offers an Undo that would take back something else.

Read the [release notes](docs/releases/v0.1.2.md) for how to update and the known limits.

## 0.1.1 (22 December 2026)

A security update. Please install it if you have 0.1.0-alpha.1.

- Security: opening a project no longer contacts a network server that the project names. Media on a network share, a mapped network drive or a device outside your workspace folder shows as not available, and says why. The engine refuses such paths before it asks the disk about them, unless you allowed a folder there yourself.
- Security: a media file can no longer make the engine read other files or go online. A playlist named as a video, such as an ffconcat, HLS or DASH file, is refused. The engine reads MP4, MOV, M4V, M4A, MKV, WebM, WAV, MP3, FLAC, AAC and OGG, and MPEG-TS, AVI, AIFF and W64 under one of those names, by what a file holds and not by its name.
- A file Tomada can't read as video or sound now says which kinds it reads.
- Choosing several files on Home puts them all on the timeline, in the order you chose.
- A value typed for a clip is saved on that clip, at the frame where you typed it, wherever the playhead or the selection goes before you press Enter.

Read the [release notes](docs/releases/v0.1.1.md) for how to update and the known limits.

## 0.1.0-alpha.1 (22 December 2026)

Tomada’s first public alpha is available for Windows. Edit video on the timeline yourself or ask your own Claude Code or Codex to make a cut. Each change appears in the open project, and you can undo it.

Read the [release notes](docs/releases/v0.1.0-alpha.1.md) for installation instructions, editing features and known limits.
