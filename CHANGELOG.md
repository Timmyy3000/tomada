# Changelog

## Unreleased

- Security: a path in a project is judged before the disk is asked about it. A project from somebody else could name a file on a network server, and drawing it on Windows contacted that server, which may be sent sign-in details. Such paths are refused untouched unless you allowed a folder there yourself.
- Security: the app no longer looks up media on a network share, a mapped network drive or a device when a project names it, unless it is in your workspace folder. Media shows it as not available, and why.
- A file Tomada can't read as video or sound now says which kinds it reads.
- Security: a media file can no longer make the engine read other files or open network connections. A playlist named as a video, such as an ffconcat, HLS or DASH file, is refused. The engine reads MP4, MOV, M4V, M4A, MKV, WebM, WAV, MP3, FLAC, AAC and OGG, and MPEG-TS, AVI, AIFF and W64 under one of those names, by what a file holds and not by its name.

## 0.1.0-alpha.1 (22 December 2026)

Tomada’s first public alpha is available for Windows. Edit video on the timeline yourself or ask your own Claude Code or Codex to make a cut. Each change appears in the open project, and you can undo it.

Read the [release notes](docs/releases/v0.1.0-alpha.1.md) for installation instructions, editing features and known limits.
