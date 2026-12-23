# Changelog

## Unreleased

- **An overlay with its sound, from one file.** A video with transparency, such as ProRes 4444 or VP9 in WebM, is drawn with it: over the tracks below, in frames, the live preview and exports. It took a file for the picture, one for the mask and one for the sound. A clip an older version added stays the rectangle it was: add it again to change that. See [videos with transparency](docs/pictures.md#videos-with-transparency).
- **A number that counts.** Put `{number}` in a text layer, give it `number`, and set keys of property `number`: from 0 to 100 is one layer and two keys. With `separator` it is written 1,250, 1.250 or 1 250. See [text that changes with time](docs/changing-text.md).
- **Words on the beat.** `word_times` gives each word of a line the moment it appears. It stays one line to edit: change a word, and those after it make room.
- An effect that changes over time goes on through a split or a trim of a photo or a logo, as it does on video.
- A small logo with an effect or a blur has edges as smooth as without.
- A matte video can mask a photo or a logo, and plays from where the picture starts.
- Contract 0.50.0. A project saved by this version answers `newer_format` in an older engine when it holds a video with transparency.
- Contract 0.49.0. A project with a number, timed words, a matte on a picture, or a picture that was split or trimmed at its start answers `newer_format` in an older engine.
- The list of tools an agent reads is a little over half as long, with the same operations, fields and rules. Six tools that only an app has a use for are served and no longer listed.
- `set_motion` takes a motion with a `start` on a layer that has a time of its own: as a delay after the layer appears, and the reply's notes say so.
- `edit_apply` notes what an edit may not have meant: a layer that no frame shows, a shape whose first position key moves it off its place, and sound that goes on over black after the last picture.
- `edit_undo` with `to` where everything is already as it was succeeds, and says that nothing changed.
- Clearer refusals: a `source_in` past the end of a file, which two keys are at one time, and the properties a group's keys can have.
- A path in a folder that does not exist says so, with `not_found`. It said `unsafe_path`.
- A video whose frame times are only rounded, as in every Matroska file and in Tomada's own mattes, is no longer reported as having irregular ones.
- `effect_create` lists the names Tomada keeps when it refuses one of them.
- `matte_make`: the refusal that asks for the model download gives the words to repeat once the user agrees, and they hold in any later session too.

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
