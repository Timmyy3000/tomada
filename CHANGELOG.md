# Changelog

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
