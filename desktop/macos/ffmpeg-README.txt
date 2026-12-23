FFmpeg 9.0.2 in Tomada for Mac
==============================

Tomada for Mac carries two programs of the FFmpeg project, ffmpeg and ffprobe, unmodified and as programs of their own
that Tomada starts. They are under the GNU General Public License, version 3 (ffmpeg-LICENSE.txt beside this file).
Tomada itself is under the MIT License.

Who built them
  Martin Riedl, https://ffmpeg.martin-riedl.de/ (macOS, Apple silicon, release 9.0.2 of 20 September 2026)
  https://ffmpeg.martin-riedl.de/download/macos/arm64/1789931890_9.0.2/ffmpeg.zip
    SHA-256 c8ed4c4e6978a03c485edbfe4e0a5dc2380f8a30bba5150531b31b094492d924
  https://ffmpeg.martin-riedl.de/download/macos/arm64/1789931890_9.0.2/ffprobe.zip
    SHA-256 fcbe839537485eaee7a7a8bc5cbc0f90d53617e80943e8a5b2e31cb851197ea6
  When Tomada for Mac is packed, the two programs are signed again with the rest of the app. Nothing else changes.

Their source
  FFmpeg:       https://github.com/FFmpeg/FFmpeg/tree/946fcce07b6dcd0331c8cc609192aeff5e1924f8 (n9.0.2)
  x264:         https://code.videolan.org/videolan/x264/-/tree/0480cb05fa188d37ae87e8f4fd8f1aea3711f7ee
                (the build takes x264's master branch; this was its newest commit on that day)
  How they are built, with the version and the download address of every other library inside:
                https://git.martin-riedl.de/ffmpeg/build-script/src/commit/6a611e19870e197bc37c6e4c7fccddebd3715466

The full list of libraries and the build's configuration
  https://ffmpeg.martin-riedl.de/download/macos/arm64/1789931890_9.0.2/versions.txt
  or run the program inside the app: Tomada.app/Contents/MacOS/ffmpeg -version
