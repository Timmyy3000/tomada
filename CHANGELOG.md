# Changelog

## Unreleased

- **`glow`** and **`soft_shadow`**, for words, graphics and clips: light that spreads from what is lit, and a shadow that also falls outside a clip smaller than the frame.
- **`block_wipe`**, a transition in which the next picture opens through a grid of blocks, a little further in every frame. `add_transition` takes it, and any effect file of kind `transition`, with `params`.
- Effect files can read a wide, smooth blur of their picture with `soft`, and draw past the edge of a clip with `past_edge`.
- Effects on text and graphics are drawn only where they show, and one that stands still is drawn once and laid over each new frame. An effect file can say how far from the ink it draws with `reach`; `effect_test` warns when that is too little. One without it is drawn from the moment its layer is on screen, also before the first letter appears, so a plate behind words no longer pops in with them.
- A render names an effect whose loop had to be stopped, in `warnings`.
- History: a short list of steps in pages, each with who made it, when, and how much it added, removed and changed; `edit_undo` with `to` makes everything as it was at an earlier step, as one new edit. Undo and redo say what they took back. See [history](docs/history.md).
- For agents, fewer calls to see their work ([looking](docs/looking.md)): `render_png` gives the picture in its reply and needs no file; `render_sheet` shows many frames on one sheet, each with its time, and can choose the ones around cuts, transitions and keys; `edit_apply` says where each changed layer came to lie and which edges it goes past; `project_status` with `detail: "start"` says what a project holds and what fonts and effects there are.
- **Pictures.** A PNG, JPEG or WebP is imported with `media_import` and placed with `add_clip`, for as long as you like, with its transparency: photos in a sequence, a logo over video. See [pictures](docs/pictures.md).
- `add_vector` takes a `path` and a `fill` for a shape of your own, so a bar or a circle needs no SVG file.
- A video with transparency says at import that it is not drawn, and how to keep the cutout with a matte.
- The server's instructions fit in the 4,096 characters some clients read, and an argument that does not fit is refused by name.
- Bundled fonts are found however their name is written ("dm sans", "DMSans-700"), and a font that is not found is answered with the names of those there are.
- Contract 0.48.0. A project with one of the new transitions, with a picture as a clip, or in which somebody went back to an earlier step, answers `newer_format` in an older engine. Tomada 0.2.0 answers `invalid_effect` where a project uses `glow`, `soft_shadow` or another effect with `reach`; use this version or a newer one for it.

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
