# Changelog

## Unreleased

- The frame cache packs and reads its frames a little faster: an export made again is 3 to 6 % quicker in our measurements. Frames kept by an earlier version are drawn again once.
- **Exports of video are faster**, above all of 4K: the graphics card makes the colours of most footage, which FFmpeg did before. The pictures are the same to the last bit. A long film also exports faster, as frames that don't fit into the cache are no longer packed for it. See [who makes the colours](docs/incremental-rendering.md#who-makes-the-colours).
- **`npx tomada setup` gives your agent the engine itself, not `npx`.** Agents start their servers in the project's folder, and `npx` and `bunx` take packages and settings from there, so a folder from somebody else could run its own program in place of Tomada. `setup` now copies the engine to Tomada's own folder, and the agent starts it, with FFmpeg, by its whole path. **If you ran `setup` before, run `npx tomada@latest setup` once more,** outside of folders from others. See [the npm package](npm/tomada/README.md#run-npx-outside-of-folders-from-others).
- `npx tomada setup --print` prints the entry for an MCP client that `setup` doesn't know: the engine and FFmpeg by their whole paths, without `npx`.
- Messages and the guide no longer tell an agent to run `npx` in a project. They ask for the person to run it elsewhere.
- The engine uses programs and libraries of the system and those you name, never ones that lie in the folder it is started in. FFmpeg is found in the whole folders on `PATH`, or where `TOMADA_FFMPEG` says. What comes before the engine, such as `npx`, still reads the project it is started in. See [the engine process](docs/engine-process.md).
- **Stopping the export of a film leaves no hidden file behind.** FFmpeg ends with the engine that started it, also when that is stopped by force. Before, it could still write a `.film.mp4.….tmp` beside your exports. What a stopped engine leaves is removed when the next one starts. Files that older versions left stay; you can delete them.

## Unreleased, with contract 0.61.0

- **Speed ramps.** `set_speed` with `at` goes over to another speed from that moment on, smoothly and with the sound: slow down at 3 s, back up at 6 s. Both times are those of the finished film. A clip can have many, and is cut, trimmed and moved like any other, with exactly the same frames and samples. See [speed ramps](docs/speed.md#speed-ramps).

## Unreleased, with contract 0.60.0

- **Zoom on what you point at.** `set_transform` takes `zoom`: a point or a box in the picture as a frame shows it, how much and from when to when. The point ends in the middle, or as near as it comes without the picture's edge showing, also for a clip that is cropped, turned, at another speed or in a moving group. What comes of it is ordinary keyframes, and one undo takes it back. See [zoom to a point](docs/effects-keyframes-transitions.md#zoom-to-a-point).
- **Black beside a moving picture is told.** When keys move a clip that filled the frame so that it no longer does, the reply says which clip, from when and how much is bare.
- **An export has a quality.** `render_range` to an `.mp4` takes `quality`: `draft` for a small file, `high` for an upload. Without it the file is what it was, to the byte. The `.mp4` is the one for YouTube; an `.mkv` is lossless and very large. See [the quality of an export](docs/reference.md#the-quality-of-an-export).

- Captions begin a sentence with a capital also where the "um" before it was cut out, or had been written small, and keep the full stop that stood behind one.

## Unreleased, with contract 0.59.0

- **Ums and long pauses go in one step.** `speech_tighten` takes the fillers `transcribe` heard out of a clip, a stretch or the film, and shortens pauses longer than you like. It cuts only where it is quiet, never through a word, and says what went and what it left in. It can show the list first. Picture, sound, captions and titles stay together, and one undo brings all of it back. See [speech](docs/speech.md#ums-and-long-pauses).
- On a Mac, `transcribe` and `matte_make` ask for about two seconds how much memory is free before they refuse for too little: the number is too low for a moment while the system makes room.

## Unreleased, with contract 0.58.0

- **Real logos.** An SVG may have linear and radial gradients, rectangles with round corners, circles and the other shapes, faded groups, `<use>`, clip paths, masks of solid shapes, and colours set by class, as Figma, Illustrator and Inkscape write them. It is drawn as a browser draws it and stays sharp at any size. Text, soft masks, filters and pictures inside one are still refused by name. See [the SVG subset](docs/editable-type.md#the-svg-subset).
- `group_range` with `split` takes a stretch out of the middle of a clip with its sound. It was refused. Cut at one end across several clips with sound, it linked the pieces of all of them with each other; now each picture keeps to its own sound.
- Contract 0.58.0. An older engine refuses such a drawing by name.

## Unreleased, with contract 0.57.0

- **Captions from speech.** `captions_make` turns what `transcribe` heard into captions, broken where a person would break them, for the film, a clip or a stretch, in one edit you can undo. A few words at a time for vertical video. Captions you have stay, and after a cut they can be made again with your corrections. See [captions](docs/captions.md#captions-from-speech).
- A downloaded model is no longer deleted as damaged when only the memory ran out while it was checked. `transcribe` says that too little memory is free before it loads its model, and how much it takes.
- **Cutting people out takes a gigabyte less memory** on computers without a graphics card for it, with the same result. With too little free, `matte_make` says so before it begins. It and `transcribe` answer `out_of_memory` then.
- **Busy films keep playing.** Where more clips play at once than the computer keeps up with, the live preview plays the smallest from small copies, softer while they move. Paused and exported, every clip is read from its original. The app keeps up to 512 MB of these copies in its own folder. See [live preview](docs/live-preview.md).
- Media in the project's folder or below it is stored by its path from that folder. The project finds it after the folder is moved, and whichever folder above it, or that folder itself, is opened as the workspace. Engines since 0.1.2 read such a project. A project from before stays as it is; what is imported into it from now on is stored this way. A project moved without its media no longer finds media stored this way: import the files again.
- `project_create` says so when the project is in a folder below the root and there is media outside that folder, which the app may not find.
- A notice of new media (`project_watch`) names media of an exported project from the workspace root, as every other reply does, and no longer as `./media/…`.

## Unreleased, with contract 0.56.0

- **A value can jump.** With `ease` `hold` a key's value waits for its time and is there at once, for everything that takes keys: clips, their sound, effects and masks, text, drawings and groups. It took two keys a frame apart. See [keyframes](docs/effects-keyframes-transitions.md).
- **Round and dashed lines.** A drawing's strokes keep their round or square ends, their round or cut corners and their dashes, also while they draw themselves. See [strokes](docs/motion.md#strokes).
- **Running out of memory is said.** An export on a computer with no memory left ended without a word. Now the call says so and what helps, and the engine goes on, or answers before it has to end. An FFmpeg that ends by itself is told apart from that.
- Contract 0.56.0. An older engine answers `newer_format` for a project with a held key. A drawing with such strokes it refuses by name.

## Unreleased, with contract 0.55.0

- **Motion blur.** `set_shutter` with `shutter` 180 blurs a clip, a picture, a text or a drawing along the way its own keys move, scale and turn it, as a film camera would. It is one number for each, or for a whole group, and off until it is set. What stands still is drawn as before. See [motion blur](docs/effects-keyframes-transitions.md#motion-blur).
- With `push`, `set_speed` and `move_group` move later captions of no group too when captions of any group go along, so that they keep their order.
- **A group blurs as one picture.** With `set_shutter` on a group, what its own keys move blurs as a whole, its clips and layers together.
- Contract 0.55.0. An older engine answers `newer_format` for a project with motion blur.

## Unreleased, with contract 0.54.0

- **A part of a film fades as one picture.** A group's opacity keys are of all of it together, clips included: nothing in it shows through anything else any more. In an older film that changes a frame only where layers of a faded group overlap.
- **An effect on a group.** `add_effect` takes `group`: blur, colour or a look of your own on a part of the film, titles and all.
- A group's keys move, scale and turn its clips too.
- Contract 0.54.0. An older engine answers `newer_format` for a project with keys on a group that has clips, or an effect on a group.

## Unreleased, with contract 0.53.0

- **Your agent can find what is said.** `transcribe` writes down a recording word by word, with a time for each word and how sure it is, on your own computer. The words follow a clip through cuts, moves and changes of speed. The first use asks before it downloads the speech model, about 0.7 GB, once for all your projects. See [speech](docs/speech.md).
- A model download that is cut off, for speech or cutouts, goes on where it stopped.
- Speech recognition by NVIDIA Parakeet TDT 0.6B v3, CC BY 4.0.

## Unreleased, with contract 0.52.0

- **A part of a film moves as one.** `group_range` puts everything between two times in a group: clips, their sound, captions, titles. `move_group` then moves all of it, to the exact time. What lies there only in part is left out, and the reply says so first; `split` cuts the clips there. A group can also be made of a selection, by ids. See [groups](docs/groups.md).
- Such a group is hidden, with its sound silent, locked, trimmed, renamed, taken apart and removed like one of layers.
- `move_group` and `set_speed` with `push` move what comes later along, whole parts with their captions and titles.
- Your agent can look up how to do things in Tomada, and what to tell you when Windows, your screen or a download is in the way. The same guide is in [Tomada for agents](docs/agent-guide.md).
- Ask for warmer or cooler colours and see the difference. An effect that's already on a clip keeps its look.
- Contract 0.52.0. An older engine answers `newer_format` for a project with clips or captions in a group.

## Unreleased, with contract 0.51.0

- **Faster, slower and backwards.** `set_speed` plays a clip with its sound at any speed from 1/100 to 100, backwards below 0, or makes it last exactly as long as you say. The pitch follows, as from a tape, and the reply says so. See [speed](docs/speed.md).
- **Freeze a frame.** `set_speed` with `speed` 0 holds a frame of a clip for as long as you say, from its middle or its end. The sound goes on under it, or waits. See [speed](docs/speed.md).
- The sound of a clip at an odd speed, or set to an exact length, is ready up to eight times sooner while it plays: how it is resampled is worked out once and not for every half second. Every sample is the one it was.
- Contract 0.51.0. An older engine answers `newer_format` for a project with a clip that has a speed or holds a frame.

## 0.5.0 (24 December 2026)

A clip and its sound stay together as you edit.

- Move, trim, split or delete either one and the other follows.
- Hold **Alt** and drag an edge to start the sound before the picture.
- Choose colours and outlines for one caption or all of them.
- Ask for a blurred background without a shadow of the person in it.
- Lay a transparent ProRes 4444 or VP9 video over your footage, with its sound, from one file.
- Ask your agent to find loud peaks and show you which clips they come from.
- Ask for YouTube loudness on export, or for music that swells and sinks when you want it to.
- See how much of your processor, memory and graphics card Tomada uses in **Settings > Monitoring**.

**Keep a copy of your project before you edit.** Moving, trimming or splitting a clip with its sound links them, so this affects most projects you edit. Once a project uses linked clips, transparent video, the new cutout settings, volume keyframes or captions with a colour or outline, 0.4.2 can't open it. Undoing the edit won't change that.

Read the [release notes](docs/releases/v0.5.0.md) for how to update and the known limits.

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
