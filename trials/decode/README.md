# Trial: a decoder that stays open

For the performance release. Today every jump to another place of a film starts a new FFmpeg. Here one decoder stays open and seeks.

`dec.c` is built twice: as `dec.exe`, a helper with one process for each decoder, and as `dec.dll`, only to measure what the helper costs. The engine uses the helper on Windows when `TOMADA_DECODER` names it (`src/media.rs`, `Open`). Without it, and wherever it fails or dies, the ffmpeg program reads as before.

- **Limits:** the same formats and `file` alone, as for the program. Playlists and addresses are refused.
- **Frames** come through memory with a name of its own; the engine copies each one out.
- **Check:** `check.py` makes awkward films and compares the pixels with the FFmpeg the app ships. The workflow "Decode trial" runs it.

## Which FFmpeg
`autobuild-2026-09-30-13-08`, `ffmpeg-n9.0.2-17-g2a571b6068-win64-lgpl-shared-9.0`, of BtbN/FFmpeg-Builds; its hash is in the workflow.

**It must be 9.0, like the FFmpeg the app ships.** 9.1 turns 4:2:0 pictures into RGB differently, also in its own program: up to 27 of 255 in the films tried. So the helper and the program have to change version together, and frames kept in the cache are then drawn anew.

## Licence, for the decision whether it ships
Not legal advice.
- The build is configured without `--enable-gpl` and with `--enable-version3`: LGPL version 3 or later. No x264 or x265.
- **Download:** the six libraries it needs (avcodec, avformat, avfilter, avutil, swscale, swresample) are 151 MB, 38 MB packed with 7-Zip; the helper itself is under 0.2 MB. avcodec holds many encoders and codecs we don't use. A build of our own with only the decoders we need should be much smaller; not tried.
- **What shipping it asks for:** the texts of the LGPL 3 and the GPL 3 it refers to; a notice that FFmpeg is used under the LGPL; the exact source of the libraries and how they were built, offered for as long as the app is; the libraries as separate files a user can replace; nothing in our terms that forbids that or taking them apart for it.
- **Third parties:** the build contains other libraries (dav1d, libvpx, libaom and more), each with a notice of its own. A list has to be made from the exact build before it ships.
- Patents on codecs are a question apart from the licence, and the same as for the FFmpeg shipped today.
