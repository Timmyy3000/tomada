# Changelog

## Unreleased

- History: a short list of steps in pages, each with who made it, when, and how much it added, removed and changed; `edit_undo` with `to` makes everything as it was at an earlier step, as one new edit. Undo and redo say what they took back. See [history](docs/history.md).
- For agents, fewer calls to see their work ([looking](docs/looking.md)): `render_png` gives the picture in its reply and needs no file; `render_sheet` shows many frames on one sheet, each with its time, and can choose the ones around cuts, transitions and keys; `edit_apply` says where each changed layer came to lie and which edges it goes past; `project_status` with `detail: "start"` says what a project holds and what fonts and effects there are.
- **Pictures.** A PNG, JPEG or WebP is imported with `media_import` and placed with `add_clip`, for as long as you like, with its transparency: photos in a sequence, a logo over video. See [pictures](docs/pictures.md).
- `add_vector` takes a `path` and a `fill` for a shape of your own, so a bar or a circle needs no SVG file.
- A video with transparency says at import that it is not drawn, and how to keep the cutout with a matte.
- The server's instructions fit in the 4,096 characters some clients read, and an argument that does not fit is refused by name.
- Bundled fonts are found however their name is written ("dm sans", "DMSans-700"), and a font that is not found is answered with the names of those there are.
- Contract 0.46.0. A project in which somebody went back to an earlier step, or with a picture as a clip, answers `newer_format` in an older engine.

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
