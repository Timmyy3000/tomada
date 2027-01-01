# Live preview

The engine draws the film while it plays and hands each frame to the app's page, with no file between. This page describes the channel they use.

The app starts an engine of its own for it, `tomada-mcp --live --root <folder> --no-app`, and keeps it running from project to project: the graphics card, which takes about a second to start, is then ready before the first frame is asked for. Between two projects one engine at the most waits. It speaks no MCP, and writes nothing but small copies of footage in the app's own folder.

- Engine: [src/live.rs](../src/live.rs) is the channel, [src/live/serve.rs](../src/live/serve.rs) the process
- Page: [desktop/src/live/frames.ts](../desktop/src/live/frames.ts) takes frames, [view.ts](../desktop/src/live/view.ts) draws them into a canvas
- Sample: `bun run dev` in `desktop`, then open `http://127.0.0.1:5173/live-sample.html`. A made-up engine stands in for the real one.

Frames come through memory shared with the page on Windows, and through a local connection elsewhere. A frame is the same block in both.

## A frame

64 bytes, then the pixels: RGBA, 8 bits each, top row first, no padding. Numbers are little-endian.

| Byte | Type | What |
|---|---|---|
| 0 | i32 | In shared memory the slot's count: 0 when never written, odd while it is written. In a stream the bytes `TMLV` |
| 4 | i32 | `request`: the id of the request it answers |
| 8 | i32 | `frame`: its number in the film |
| 12 | i32 | `revision` of the project it was drawn from |
| 16, 20 | i32 | `width`, `height` in pixels |
| 24 | i32 | `part`: 1 is the frame as it was asked for. More is a first look at the same frame, softer or smaller, and the sharp one follows. Of the same frame show the lowest |
| 32 | f64 | When it was ready, in milliseconds since 1970 |
| 40 | f64 | When the engine heard of the request, likewise |

The other bytes are zero.

## Shared memory

A head of 64 bytes, then the slots. Each slot has room for the largest frame.

| Byte | Written by | What |
|---|---|---|
| 0 | engine | `TMLV`, written last |
| 4 | engine | Version, 1 |
| 8 | engine | Number of slots |
| 12 | engine | Bytes from one slot to the next |
| 16, 20 | engine | Largest width and height |
| 24 | page | `at`: the frame its clock is at |

A slot takes `width × height × 4` bytes, rounded up to 64, and 64 more. There are as many slots as fit in **64 MiB**, 8 at the most: 8 at 1280x720, 4 at 2560x1440. A size of which not even 3 fit is refused, so ask for a smaller one. `layout` works this out on both sides.

**The engine** writes only over a slot that answers an older request or holds a frame before `at`. When there is none, it waits. **The page** takes the latest frame that answers its newest request and is not after `at`. It uploads the pixels, then looks at the slot's count again. If that has changed, it draws nothing. So a frame that is torn, early or for something else never reaches the screen; the last right picture stays.

The app makes the memory, because only it can give it to the page:

1. `ICoreWebView2Environment12::CreateSharedBuffer` with `layout(width, height).bytes`.
2. `DuplicateHandle` of its `FileMappingHandle` into the engine's process.
3. `ICoreWebView2_17::PostSharedBufferToScript` with read and write access. The page gets it with the `sharedbufferreceived` event.
4. The host adds `shared` to the `open` line itself. The page never names a handle.

## Lines

The app and the engine speak in JSON, one object to a line, over the engine's stdin and stdout. Ids go up, from project to project too: a line whose id is not above the last one's counts for nothing. Only the newest `show`, `play` or `rest` counts.

```json
{"do":"open","id":1,"project":"film.toma","width":1280,"height":720,"shared":{"handle":812,"bytes":29491776}}
{"do":"show","id":2,"frame":120,"revision":41,"width":960,"height":540}
{"do":"play","id":3,"frame":120,"revision":41,"width":960,"height":540}
{"do":"rest","id":4}
{"do":"close","id":5}
```

| Line | Meaning |
|---|---|
| `open` | A project, and the largest frame that will be asked for. With `root`, a folder, the engine works in that one from now on and in no other; the app's native side adds it, never the page. With `sequence`, the id of a [scene of the film](film-scenes.md), only that one, with its own first frame; without it, the film. Without `shared` the answer names a local connection |
| `show` | One frame: paused, or under the hand while scrubbing. A soft one may come first, then the sharp one |
| `play` | Frames from here on. Of the first, a soft one may come before the sharp one. The page moves `at` by the sound; the engine draws ahead of it. When the clock runs ahead of the picture, the engine leaves frames out until it has caught up, and some of those it hands over meanwhile are late |
| `at` | `{"do":"at","frame":130}`, only for a local connection |
| `close` | The project is left. The engine lets go of all that was its own, answers `closed`, and stays, with the card ready, for the next `open` |
| `rest` | Nothing is watched. The engine lets go of its open clips and of the card's memory |

### Quality

```json
{"do":"play","id":6,"frame":120,"revision":41,"width":960,"height":540,"quality":0.5}
```

`show` and `play` take a `quality` (contract 0.83.0), from 0.1 to 1: the part of `width` and `height` at which a frame is drawn that is seen for a moment. Those are all frames of a `play`, and the first look of a `show`; its sharp frame has the full size at any quality. Left out it is 1. The frame's head says how large it is.

- **The whole frame is drawn that small,** not only made smaller at the end: clips, words, masks, effects and 3D scenes, these with 8 looks in place of 32, as in a [draft](reference.md#a-smaller-quicker-draft). An effect goes on counting in the film's own pixels, so a blur or a glow is as wide in the picture as ever. [src/render/smaller.rs](../src/render/smaller.rs) puts everything in its place.
- **Footage is read no larger than it is shown.** FFmpeg halves each side up to three times on the way out, which spares most of what a frame of a large file costs. The first look of a `show` below quality 1 is read so too where there is no small copy. At quality 1 only files larger than 1080p are read so, and only a canvas larger than that is drawn smaller: any other film plays exactly as it is exported. A clip with a matte or with transparency, and one that goes backwards, is read whole. A video on a 3D scene is read as large as would fill the picture, and whole at quality 1, whatever its size.
- **At rest** the decoder of the sharp picture stays open for a step to the next one, beside the one that playing will read. Where memory has no room for both, as with 4K, it makes place after two seconds without a step.
- **Small copies** are played from wherever they are all there and lose nothing at that size, as at a quarter of a viewer 1600 wide.
- **Another quality while it plays** is a new `play` at the frame the clock is at. The decoders of before go on until those of the new size have come to a place two seconds further on. Where memory has no room for both, as with a file of 4K, or where a clip played from small copies until then, small copies stand in while a decoder starts; a clip that has none waits for it, about half a second.

The app's **Auto** goes by how many of the due frames come in time: [quality.ts](../desktop/src/live/quality.ts).

When a shown frame has rested for a moment, the engine opens the clips that come in within the next two seconds, so `show` the place where the playhead rests, also right after `open`. It opens clips ahead up to 8 in all, the nearest first. While the film plays every clip in the picture has a decoder that stays open to the end of its file, as far as there is memory for them. A clip beyond that is read once and stands still until there is room for a decoder of its own: the others play on.

Where more clips play at once than fit with two threads each, those that come in soon among them, or than the processor is reckoned to keep up with, all that the preview shows no larger than their copy play from small copies. One shown larger keeps its original as long as those in the picture fit with one thread each; otherwise the smallest give up theirs. Those copies are made before all others, while the film rests and as it plays. One that is still to come leaves its clip standing at the last picture of its own shot, but the first picture of a `play` is always whole. Of a clip that comes in within a second and has no copy yet, one picture is copied before the rest, so that there is something to hold. One that cannot be made leaves its clip with its original. Paused, and in an export, every clip is read from its original. [src/live/allot.rs](../src/live/allot.rs) decides. A clip that falls behind while it plays, because its file is too much for the computer, goes on from its copies as well where they are all there.

All that a live preview holds stays within **1 GB**, or a tenth of the computer's memory where that is less, but at least 400 MB: its decoders, the ring, the source frames kept, the small copies, the triangles and pictures of 3D scenes and, on Windows, a copy of the project itself (see [watching a project](engine-process.md#watching-a-project)). 3D scenes have a quarter of it in a film that has some, taken from the decoders. The triangles of all scenes stay, each model once however many show it, and nothing lets go of them if they are more than that quarter: a million take 30 to 110 MB. Pictures are unpacked when a scene is drawn, and the ones used last stay within what the triangles leave, or a quarter of the scenes' share if that is more. Those of the next scene are unpacked two seconds before it comes, if all of them fit there and the card has them not yet; otherwise at the cut. Once the film has rested for two seconds, as many of its other scenes as fit are given to the card, the nearest first, so that a jump to one need not wait. With what was drawn before, that is a sixth of the memory of a graphics card that has its own, at least 256 MB and at most 1 GB, and 256 MB on one that shares the computer's or doesn't say how much it has. `TOMADA_TIMING=1` tells how much of the film's scenes is there. `rest` gives it back. If the card then reports that it is out of memory, or is lost, they go and are not made ready again until the engine is started anew. They are unpacked beside the preview, which takes up to 256 MB for a moment, so that nobody who asks for something else waits for it. A scene with a picture that takes more is not made ready: one of more than about 38 million pixels, or 33 million in a sheet of cells. Unpacking takes memory of its own for a moment: about 120 MB with pictures of 2048 pixels a side, up to 500 MB for one of 8192. The same picture in several models is one, in memory and on the card. An export or a single frame keeps up to 128 MB of them. The more clips play at once, the fewer threads each decoder gets, as every thread holds pictures of its own. That counts what plays during the clip itself and in the two seconds before it: a shot by itself keeps its threads, however full the film is later. The shapes of masks are kept from frame to frame, in the small copies' share. On Windows, with the FFmpeg the app ships, there is room for 8 decoders of 1080p, or 2 of 4K. [src/live/budget.rs](../src/live/budget.rs) shares it out. The engine's own program, about 100 MB, and the card's memory are not counted. Effects add only to the card's: the layers of a frame share what they draw into, layers that stand still are kept up to 128 MB, and `rest` lets go of all of it.

When the clock goes back by more than 8 frames during a `play`, the engine starts again from there. `StreamFrames` and `SharedFrames` show nothing earlier than the picture on screen until `ask`, so for a repeated passage it is better to ask again: `ask` with a new id, then a new `play`.

While the film rests, and from the first sharp picture after `open` on, the engine also makes small copies of its footage in memory, 64 MB at the most, or less on a computer with little memory, the nearest first; when they are full, the furthest make room for nearer ones. While the film plays only those are made that it plays from, and opening another project lets go of them. The app has them kept on disk too, up to 512 MB, in `copies` in its local data folder (`%LOCALAPPDATA%\Tomada`, `~/Library/Application Support/Tomada`, `~/.local/share/tomada`, or `TOMADA_HOME`), by the hash of the footage: a film opened again has them at once, read while its first picture is still drawn. Those used longest ago go first, a damaged one is made again, and deleting the folder loses nothing. They are small pictures of the footage, and they stay there after a project or its files are deleted, until others need the room. A jump to a place that is copied shows that frame at once with softer footage; words and graphics are sharp. The copies stay when it is told to `rest`.

A line it does not understand is answered with `failed` and the line's id, or 0.

Send `rest` when the window is minimised or covered and the film is not playing. The next `show` or `play` wakes the engine.

```json
{"id":1,"opened":{"frames":2196,"frame_rate":"30"}}
{"id":3,"ended":{}}
{"id":5,"closed":{}}
{"id":3,"failed":{"code":"gpu_lost","message":"..."}}
```

When a `play` hands no frame over for half a second, the engine writes a line to stderr that starts with `[tomada] live: no frame for`: what it is waiting for, the request, the frame, the number of clips, and for each open decoder the start of its media's hash, the frame wanted and the last one given, how long ago it was started, when its first frame came, why it was not used, and how it ended. It writes another after 2 and after 8 seconds, and so on. When the next frame is there, a line says what the time went on. Names and folders of files are left out.

With a local connection `opened` also has `stream`, an address on this computer that works once. Whoever connects has 5 seconds to send the whole request. `fetch` it and give the body to `StreamFrames.read`.

## In the viewer

```ts
const source = new SharedFrames(memory); // or new StreamFrames((frame) => send({ do: "at", frame }))
const view = new LiveView(canvas, source);

// A new place, size or revision: the source first, then the engine.
source.ask(id, frame);
send({ do: "play", id, frame, revision, width, height });

// On every animation frame.
source.at(frameOfTheSound());
view.tick();
```

A frame says when its request was heard and when it was ready. With the page's `Date.now()` at the click and once the frame is drawn, a slow jump splits into the way there, the engine and the way back. With `TOMADA_TIMING=1` the engine writes to stderr what its own part went on.

Menus, handles and boxes are ordinary page elements over the canvas.
