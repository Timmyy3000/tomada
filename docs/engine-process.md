# Driving the engine from an app

A desktop app, a script or an agent host all use the engine the same way: start one `tomada-mcp` process for a workspace directory and talk to it over its standard input and output. There is no network listener and no second implementation of edits; the process holds the only truth about a project.

`scripts/engine_smoke.py` is a complete client in about 170 lines of standard-library Python. It is written to run on Linux, macOS and Windows, and has been run on Linux and on Windows 11, and is the quickest way to see whether an engine build works on a machine:

```
cargo build --release --bin tomada-mcp
python3 scripts/engine_smoke.py --server target/release/tomada-mcp --root out/smoke
```

On Windows: `py scripts\engine_smoke.py --server target\release\tomada-mcp.exe --root out\smoke`. It makes a three-second MP4 with sound, creates a project, places the picture with its sound, previews a frame, a second of video and half a second of sound, moves and trims both clips, undoes, cuts and redoes, mixes a 44.1 kHz and a 96 kHz sound and checks the result against the hash every platform must give, restarts the server and checks that the project reopens to the same state and the same frame. Pass `--keep` to look at the files afterwards.

## Starting and stopping

```
tomada-mcp [--root <workspace directory>]... [--file <file>]... [--file-list <file>] [--no-app] [--read-only] [--no-cache | --cache-dir <directory>] [--cache-max-bytes <bytes>]
```

- One process serves one workspace: one or more root directories. Projects, media and outputs stay inside them. `--root` may be given more than once, and relative paths start at the first. Without `--root` the roots are the app's project folders (see [The app beside the server](#the-app-beside-the-server)), or the current directory when there are none. The cache is in `.tomada-cache` inside the first root unless `--cache-dir` names another place, which may be anywhere.
- `--file` lets the server read one more file, wherever it is, and may be given more than once. `--file-list` names a JSON file with such files, `{"version": 1, "files": ["<absolute file>", ...]}`, read again on every call, so a caller can allow and withdraw files while the server runs; write it beside and rename it into place. See [Single files](#single-files).
- It needs the `ffmpeg` and `ffprobe` programs: on `PATH`, or named in full by the environment variables `TOMADA_FFMPEG` and `TOMADA_FFPROBE`. An app that ships its own FFmpeg sets those two.
- It takes nothing from the folder it is started in by name alone. Libraries come from the system and the engine's own folder. Programs are looked for in the whole folders on `PATH`, but not in the starting folder or in a `node_modules/.bin`. The engine works in its own folder, and so do the programs it starts. Relative arguments and `TOMADA_*` variables still count from where it was started. An FFmpeg that picks its version by files in the project's folder, as version managers do, needs `TOMADA_FFMPEG` and `TOMADA_FFPROBE`.
- Two things come before the engine and are up to whoever starts it. On Linux an empty or relative entry in `LD_LIBRARY_PATH` makes the system look for the engine's own libraries in the current folder. And `npx` reads the `.npmrc` and `node_modules` of the project it is started in, and `bunx` its `node_modules`, so neither should start the engine there. `npx tomada setup` gives an agent a copy of the engine by its whole path instead ([npm.md](npm.md#what-setup-gives-an-agent)).
- `TOMADA_ADAPTER=<part of a name>` picks the graphics adapter that draws frames. The adapter in use is logged and returned with each render that drew a frame. A preview frame shown as the source frame it is draws nothing, so its result has no `adapter`.
- The server starts the GPU on a background thread as it starts, so the first drawn frame does not wait for it. `TOMADA_GPU_EARLY=0` turns that off: the GPU then starts when a frame is first drawn. A source frame already in the frame cache is found without the GPU or running FFmpeg: the FFmpeg build that decoded it is noted beside the cache, checked against the FFmpeg program file, and FFmpeg itself is asked only before decoding. A drawn frame's key names the adapter and driver the GPU reports, so finding one waits for the GPU.
- In an export the graphics card makes the colours of most videos, once it has shown that it gives the bytes FFmpeg gives. `TOMADA_PLANES=0` leaves that to FFmpeg.
- Composited frames and decoded sound are kept in the cache, up to 2 GiB unless `--cache-max-bytes` says otherwise; `--no-cache` turns it off.
- `--read-only` opens projects to read them alone, for a look at one nobody asked to open. Without it even a render writes to a project: what the engine found out about its media, so that it needn't read them whole again. With it an edit is refused, and so are a project of the first format, which would be made over, and one whose last save was cut off, which would be put right. Outputs are still written where a call asks for them.
- To stop it, close its input. It finishes and exits with 0.
- FFmpeg and all else the engine starts end with it, also when it is stopped by force. On Windows they share a job with it. On Linux and macOS a second, idle `tomada-mcp --end-with-engine` sees to it from the first program on; it ends right after the engine, and holds the engine's stderr until it has stopped them. So wait for that to close, or on Windows for the engine to end, before you remove what a stopped export left. A signal to the engine's process group doesn't reach FFmpeg, but the engine's end does. If that second process is killed as well, as `pkill -9 tomada-mcp` does, FFmpeg goes on until it notices that nothing more comes. In a container, start the engine under an init (`docker run --init`): one stopped by force, or that ran out of memory, leaves its second process for that to clear up.
- An output is written to `.<name>.<process>-<number>.tmp` beside it, with a `.side.tmp` for its sound, and renamed when it is done. An engine stopped by force leaves these behind, and the next one that starts removes them. It knows them from a record in `writing` in Tomada's local data folder (`%LOCALAPPDATA%\Tomada`, `~/Library/Application Support/Tomada`, `~/.local/share/tomada`, or `TOMADA_HOME`), which each engine holds locked while it writes. It removes no file of an engine that still runs and none that no engine noted, so what versions before this one left stays. Two computers should not share one `TOMADA_HOME` or data folder over a network: where locks do not reach from one to the other, an engine can take the other's export for abandoned and remove its temporary file. A `--live` engine removes nothing. In `cards`, beside `writing`, a file is there while a graphics card is [tried out](incremental-rendering.md#who-makes-the-colours). What a stopped `project_export` left goes when the next copy is made in the same folder.

## Messages

- Input and output carry one JSON-RPC 2.0 object per line, in UTF-8, ended by a newline. There are no length headers. A carriage return before the newline is accepted.
- The error stream carries lines for people, each starting with `[tomada]`. Read it so it cannot fill up; do not parse it.
- One request at a time. Replies come in the order of the requests. Between them the server may send notifications, which have a `method` and no `id`: after `project_watch`, and for a call that asked for progress, never inside another message. A client that never watches and never asks for progress never receives one. A render does not return until its file is written; follow it with progress, stop it with a cancel (below), or run it on a second server so the first stays free for edits. The one exception to waiting is a player's sound: a `render_pcm_window` that arrives while an `audio_prewarm` runs makes the prewarm stop at its next chunk of about 1.4 s and answer first, with `yielded: true`, so the window waits for that chunk at most.

The handshake is two lines:

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"my-app","version":"0"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
```

The reply to `initialize` has `serverInfo.contract`, the version of the operations this build speaks (`CONTRACT_VERSION` in `src/contract.rs`). Check it at startup. `tools/list` is what an agent reads, so it is short, and it leaves out nine tools that only an app has a use for: `project_watch`, `project_unwatch`, `timeline_diff`, `render_pcm_window`, `audio_prewarm`, `effect_allow`, `fast_check`, `project_fits` and `footage_copy`. Four more, `cache_status`, `cache_clear`, `render_verify` and `project_replay`, are listed together as `upkeep`. All of them are served all the same. The operations of `edit_apply` that few edits need are listed in one line each, with the fields they must have and those that take a list. `guide` with an operation's name as `topic` gives all of it as a schema, and so does an edit that is refused for one of them, in `operation` beside `error`. What the engine takes is the same for all. An app calls them by name and goes by `serverInfo.contract` to know what is there, not by the list.

Every operation is a `tools/call`:

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"project_status","arguments":{"project":"demo.toma"}}}
```

In the reply, `result.structuredContent` is the typed result (a reply with a picture in it has only its `content`) and `result.isError` says whether the call was refused. A refusal has `{"error":{"code":"...","message":"...","head_revision":N}}`, where `head_revision` is present for `stale_revision`. The message says what was wrong and what to do.

From contract 0.28.0, `project_status` defaults to a summary. It returns `contract`, `revision`, `state_hash`, `name`, `canvas` and `timeline` (rates, master gain, target duration and clip count, or null). The current project supplies `head_revision`, `main.can_undo`, `main.can_redo`, `embedded_bytes` and counts of branches, media and assets. The layer count is for the requested revision.

From contract 0.82.0, `project_status` takes `branch` in every `detail`. `revision` and `head_revision` are then the tip of that branch, and `branch` in the reply holds its record: `name`, `title`, `tip`, `origin`, `state_hash`, `can_undo`, `can_redo` and their labels. `main` stays in the summary as it was. Without `branch` the reply is the one it always was.

For a complete read, including the `state` object, pass `"detail":"full"` in the arguments. Engines from 0.24.0 accept this option. The Rust SDK method `Workspace::project_status` always returns the complete project status.

## Progress and cancel

A long render can be followed and stopped. Both are standard MCP.

```json
{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"render_range","arguments":{"project":"film.toma","output":"cut.mp4","branch":"main"},"_meta":{"progressToken":"export-7"}}}
{"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":"export-7","progress":42.5,"total":100,"message":"drawing frames"}}
{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7,"reason":"the user pressed cancel"}}
```

- **Progress.** A `tools/call` with `_meta.progressToken` is sent `notifications/progress` while it runs, at most every 100 ms, always before its reply. `progress` rises from 0 to 100 of `total` 100 and never goes back; the last is 100. `message` says what it is doing: `mixing sound`, `drawing frames`, `finishing the file`, `writing the file`, `done`. `render_range`, `render_audio`, `render_verify` and `render_compare` report through their whole run; any other call that mixes sound or draws frames reports while it does. `media_peaks` and `media_silences` report `reading sound` while they decode a file's sound the first time, and nothing when its levels are already kept. `media_beats` reports `listening for beats` in the same way. `project_export` reports `preparing` and `copying media`, and a cancel stops it within a megabyte and removes the folder it had started. A call that succeeds always ends with 100; one that fails or is cancelled does not.
- **Cancel.** `notifications/cancelled` with the call's `requestId` stops a render at its next frame or clip, or before its file is published, and a first `media_peaks`, `media_silences` or `media_beats` within a fraction of a second, keeping nothing. The call is then answered with the error `cancelled`; MCP lets a client ignore that reply, and the server sends it so a client that waits for every reply is never left waiting. The file the render had started is removed and nothing else changes. A cancel that comes before its call is answered the same way without running it. A call with nothing to stop part-way, such as an edit, runs to its end once started.
- **Which revision.** every tool that reads a film takes `branch` and `revision`: neither is the tip of `main`, `branch` alone is its tip, and `revision` alone is that revision, whatever branch it is on. With both, the revision must be in the history of the branch, or the call is refused. The tip is read once when the call starts, so an export made while editing goes on is wholly of that one revision, which its result names. Before contract 0.82.0 only `render_range` and `render_audio` took `branch`, and not together with `revision`.

## Watching a project

An app that shows a project wants to know when someone else edits it. `project_watch {project, branch?, branches?}` starts that, `project_unwatch {project}` stops it, and closing the server stops everything.

While a project is watched, the server sends one line per event:

```json
{"jsonrpc":"2.0","method":"notifications/tomada/revision","params":{"project":"film.toma","branch":"main","revision":13,"state_hash":"...","previous_revision":12,"can_undo":true,"can_redo":false,"undo_label":"Tighten the intro","author":"an agent","own":false}}
{"jsonrpc":"2.0","method":"notifications/tomada/media","params":{"project":"film.toma","added":[{"hash":"...","name":"take2.mp4"}],"removed":[]}}
{"jsonrpc":"2.0","method":"notifications/tomada/branches","params":{"project":"film.toma","name":"short-cut","title":"The short one","tip":14,"origin":12,"author":"an agent","own":false,"changed":{"kind":"edit","at":"...","author":"an agent","label":"Shorter intro"},"created":{"at":"...","author":"an agent"}}}
{"jsonrpc":"2.0","method":"notifications/tomada/watch_ended","params":{"project":"film.toma","reason":"..."}}
```

- **`revision`** is sent when the tip of the watched branch moves: an edit, an undo or a redo, by any process. A commit made through this server is reported too, with `own: true`, so a client has one path for "the timeline changed" and skips a revision it has already applied. `author` is the name the committing MCP client gave in `initialize`, when the file records one; `history_list` shows it per revision. It is kept beside the history and is no part of the state or its hash.
- With **`replaced: true`**, from contract 0.87.0, another film has been put in the file's place: the one that was watched is not in its history. Nothing the client knew holds for it, so it reads everything again with `project_status`. `revision` may be lower than the last one, or the same. `branch` is `main` when the new film lacks the watched branch. Until this server has read the film with `project_status`, it refuses every commit to it, and every import into it, with `stale_revision` and without `head_revision`, also one that came before the notification: it was planned for the other film. The field is left out otherwise.
- Commits that land between two looks at the file arrive as one notification. `previous_revision` is the tip this watch last reported. When it is not the revision the client last applied, the client asks for the diff from the one it did apply.
- **`media`** is sent when a file is linked or relinked. An import makes no revision, so it has its own notification; `added` holds whole media records.
- **`branches`** is sent only when the watch was started with `branches: true`, from contract 0.82.0. There is one for each branch that was made, moved or given another title since the last look, the watched one too, after its `revision`. `author` is who made the tip, or the branch when it is new; it is left out when only the title changed. `title` is left out when there is none. `changed` and `created` are those of the [list of branches](reference.md#titles-of-versions), so a client knows at once who made a new branch. To have the whole list without a gap, start the watch first and then read `project_status` with `detail: "full"`.
- **`watch_ended`** is sent once if the file can no longer be read, and the watch is gone. A file that is missing, or isn't a whole project, is given ten seconds first: somebody may be putting another one there.
- Watching one project again moves its watch to the branch named. A watch follows one branch of one project; `branches: true` adds where the others are.

To apply a change, call `timeline_diff {project, from_revision, to_revision}`. It returns whole clips in `clips.added` and `clips.changed` as they are at `to_revision`, ids in `clips.removed`, track settings in `audio_tracks`, the highest track with a clip per stream in `tracks`, and in `sections` the names of other parts that differ and are read again with `project_status` using `detail: "full"`. The two revisions may be any distance apart, in either order, on any branches. `state_hash` is that of `to_revision`. A `from_revision` the file does not hold gives `{"reset": true}`: read `project_status` with `detail: "full"`.

How it works, and what it costs:

- Filesystem events prompt an immediate check of SQLite’s data version. A 50 ms file size and timestamp check and a once-per-second SQLite check cover missed events and unavailable watchers. Only a changed data version triggers a read of the tip and media.
- With nothing watched the server does not look at all. `project_watch` starts the looking at once, so the first commit after it is seen as fast as any later one.
- A watch doesn't stand in the way of a project that is renamed, deleted or replaced. On Windows, where an open file can't be, it opens the file only for a moment: when something has changed, and once a second to be sure. Other calls open it as long as they run, so a rename that comes during a picture or an export fails there and is tried again. There the live preview plays from a copy of the project in memory, from a moment after Play. That is part of its gigabyte, so only a project of up to about 200 MB has one, and a smaller one on a computer with less than 10 GB; any other stays open while it plays.
- `scripts/perf.py --only live` measures it with two servers on one project: the time from a commit in one to the notification in the other, a diff one revision apart on 200 clips, and the processor time of the watching server over five quiet seconds. The budgets are 100 ms, 20 ms and 0.1% of one core.

## A save that was cut off

While SQLite saves, `film.toma-journal` holds the pages as they were. When the program or the computer stops in the middle, it stays there, and the next one that opens the film puts it right with it. SQLite takes any file of that name for this film's own. So where another film was put in the place of one that crashed, it would overwrite that film with pages of the old one, often without anybody being told.

The engine therefore looks before SQLite does, whenever a journal lies beside a film that nobody is writing to. It tries both on a copy, the film as it is and the film with the journal, and holds the two against each other. A film's own journal takes back one save and no more: the history before that save is the same, the film has counted one save more at the most, and the journal was written in the moment of that save. Whole means that SQLite finds no fault in the pages, that the history leads to the state whose hash is stored with it, and that what is embedded has the bytes its hash says.

| What it finds | What happens |
|---|---|
| The journal is the film's own, or changes nothing | SQLite plays it back, as ever. The film is what it was before the save that was cut off |
| The film is whole, and the journal is another film's | The film stays as it is. The journal is kept as `film.toma-journal-left`, which nothing reads |
| It can't be told | `corrupt`: nothing is opened and nothing changed. The message names both files and says what to do |
| Nothing makes the film whole | The same |

- One case is taken for the film's own and isn't: a copy of the film that crashed, changed by one save within ten seconds of the crash and put back in its place. It loses that save, as it did before.
- A mend can be cut off too. When the film was written to long after the save that the journal is of, the engine can't tell that from a film that was copied over, and answers `corrupt`. Somebody who knows that it is the film that crashed gives the journal today's date (`touch film.toma-journal`) and opens the film again.
- The check needs room for one more copy of the film in the temporary folder. Without it nothing is changed, and the answer is `no_space`.
- Meanwhile others wait for the film, and are told that it is locked after a while. It is done once: afterwards no journal lies there any more.
- An engine that only reads (`--read-only`) changes nothing here either. It answers `unsupported` until the project was opened by one that may write.
- A film without a journal is opened as fast as ever.

## The app beside the server

An agent's own server and the desktop app are two programs. So that "edit the project I have open" works, the app leaves two small records in the per-user Tomada folder and the server reads them. The server never writes those records. The only thing it may write in that folder is a `models` folder of models for cutouts and speech, and only when `TOMADA_MODELS` is unset and a call asks for a download (on macOS, or with `TOMADA_HOME` set; see [speech.md](speech.md)).

The folder is `%APPDATA%\Tomada` on Windows, `~/Library/Application Support/Tomada` on macOS, and `$XDG_CONFIG_HOME/tomada` (or `~/.config/tomada`) elsewhere. The environment variable `TOMADA_HOME` names another.

- `roots.json` holds the app's project folders, the default first: `{"version": 1, "roots": ["<absolute folder>", ...]}`. A server started without `--root` uses the ones that exist. It is read once, at startup.
- `sessions/<pid>.json` is written by each running app:

```json
{ "version": 1, "pid": 4242, "app_version": "0.9.0", "started": "2026-12-20T10:00:00Z", "updated": "2026-12-20T10:00:30Z",
  "projects": [{ "path": "C:\\Users\\me\\Tomada\\film.toma", "branch": "main", "revision": 12 }],
  "files": ["C:\\Users\\me\\Downloads\\clip.mp4"] }
```

The app writes it to a temporary file and renames it, rewrites it when a project is opened or closed or its branch or revision changes and at least every 30 seconds, and deletes it on a clean exit. The server goes by the file's modified time: a record not written for 90 seconds is passed over, which is how the record of an app that crashed stops counting. It does not look at `pid`, and it ignores fields it does not know. `path` must be absolute.

- `app.json` says where the app is, for `tomada-mcp watch`: `{"version": 1, "app_version": "0.9.0", "exe": "<absolute file>", "watch": true}`. The app writes it at each start; `watch` says that it can show a film without its editor.

`tomada-mcp watch <film.toma> [--at <seconds>]` starts that program with `<film.toma> --watch <ask>`, where `ask` is a name for this one question, and waits for the app's answer in its session record: `"watch": [{"ask": "<ask>", "shown": true, "says": "<a sentence>"}]`, the last few of them. A running app takes it over from the second start. Films asked for at once are shown one after the other (`watch.lock`). It ends with 0 when the film is shown and with 1 otherwise, and prints the sentence either way.

What the server does with them:

- The folder of each project in a live record counts as a workspace root for as long as the record lists it (a project at the top of a disk is the exception: the whole disk is never a root). This is read on every call, so a project the app has just opened is reachable at once and one it has closed is not.
- Each of `files`, which may be left out, can be read for as long as a live record lists it: see [Single files](#single-files).
- `app_session` returns the roots, the single files and, for each running app, its open projects: `path`, `project` (what to pass to every other tool), `branch`, `shown_revision` (what the app wrote) and `revision` (the tip of that branch in the file now, which is what the next edit must expect), `title` when that branch has one, and `review`, the file with the person's [review notes](review-notes.md) on that film, when there is one. The server's instructions tell an agent to call it first when the user gives no path.
- A call that reads or edits the film without `branch` or `revision` means `main`. When the app shows another version of that project and not `main`, the reply has a line in `notes` that says which, and an error has it at the end of its message.
- `--no-app` turns all of this off: the server reads neither record, and `app_session` reports only its roots.

Anything running as the user can write these records, so they can widen what a server reaches to any folder that user can name. A server that must stay inside the folders it was given is started with `--no-app`. The rules for outputs are the same in every root: no output replaces a project or a source file it links.

## Single files

A project may link media outside its folder, such as one clip in Downloads. Allowing that one file, rather than its folder, lets a server read it and nothing beside it. A file is allowed with `--file`, in the `--file-list`, or in the `files` of an app's record.

- It can be imported (`media_import`, `asset_import`, `effect_create` with `path`) and decoded wherever a project links it. It is named by its absolute path.
- It is only read. No output goes to its folder or replaces it, and a `.toma` file allowed this way is still not opened: a project is written to, so its folder must be a root. The one exception is to [bring it into a film as a scene](film-scenes.md#a-project-from-another-folder), for which it is only read.
- Where a path leads decides, not its name. A link in a root to an allowed file reads that file, and one outside the roots is refused like any other path there; a link in the place of an allowed file that leads elsewhere is refused. `--file` allows the file its path leads to when the server starts. In a list or a record the file must be named itself: an entry that is a link is passed over.
- Withdrawn from the list or the record, or moved, it is refused from the next call on, as media that is missing.
- What is allowed is read once for each call, at its start. A long export goes on with what was allowed when it began.
- Withdrawing a file also ends the use of what the engine kept of it: its cached frames, sound and peaks are not returned.
- A path is checked and then opened, in two steps. Someone who can write to the file's folder can swap the file, or put a link in its place, between the two, and the engine then reads what is there. Its content hash is checked against the one imported, but not at that same instant. Allow files only in folders that nobody else can write to.
- No tool allows a file: only who starts the server, or writes the list or record, can.

## Paths

- A path argument is relative to the first workspace root. An absolute path is accepted only when it lies inside one of the roots, or for reading when it names a [file allowed by itself](#single-files); anything else is refused with `unsafe_path`. Media has to be inside the workspace before `media_import`; the engine links it there and never copies it.
- A path is judged as text before the disk is asked about it, whether a caller gives it or a project holds it: asking about `\\server\share\x.mp4` makes Windows contact that server, and a project can come from somebody else. Two kinds pass: a relative path that stays in the first root, and a whole path (`C:\...`, or `/...` elsewhere) inside a root or of a single allowed file, by its real path or the one it was given by. Links on the way are read and judged the same way before they are followed.
- A path on a network share passes only when a root, or the allowed file, is on that share. Any other spelling is refused, naming the server when there is one: `\\.\` and `\\?\` paths other than the `\\?\C:\...` and `\\?\UNC\...` the engine writes itself, paths from the top of the current drive (`\x.mp4`), and drive paths without a slash (`D:x.mp4`).
- Paths in results are absolute and resolved. On Windows they take the long form that starts with `\\?\`.
- File types are checked by extension: `.toma` for a project, `.png` for a frame, `.wav` for sound, `.mkv` (lossless) or `.mp4` (for viewing) for a range. An output replaces an existing file only with `"overwrite": true`, and never the project or a source file it links.

## Rules a client has to follow

- **Times are exact.** A time is an integer or a fraction of seconds as a string, such as `"7/10"`. A JSON number with a decimal point is refused. A frame is `1/frame_rate` seconds; `delta_frames` takes whole frames where an operation offers it. Results give times as strings.
- **A project from a newer engine is not a damaged project.** A call that fails with `newer_format` means the file holds something only a newer engine writes; the message names that engine's contract. Tell the user to update, and to close the agent and open it again: it keeps the engine it began with. An agent that `npx tomada setup` connected has an engine of its own, which `npx tomada@latest setup` updates. `corrupt` means the file failed verification.
- **A graphics card can fail while the engine runs.** A call that draws then fails with `gpu_memory` (too little free graphics memory) or `gpu_lost` (the card stopped or was reset), and its message can be shown as it is. No file is left and nothing from the failed frame is cached. The engine stays up, gives back the graphics memory it held and starts the card again at the next frame it draws, so the same call can be sent again. Standard error gets a line starting `[tomada] graphics failure on`, with the sizes the engine had asked for: include it in a report. (Contract 0.37.1; before it the engine ended.)
- **The computer can run out of memory.** A call then fails with `out_of_memory`, and its message can be shown as it is. `transcribe` and `matte_make` answer with it before they load their models, when too little is free. The engine keeps 64 MB aside for this: when it is refused memory it gives that back, the call stops at its next frame, and the same engine takes the next call. If that is not enough, it answers the running call, writes a last line to standard error and ends with exit code 86; it has to be started again. What it was writing is then left beside the output, under a name that starts with a dot and ends in `.tmp`. An FFmpeg that says it had no memory gives the same error. One that ends without a reason gives `media` with "FFmpeg ended unexpectedly", how it ended, and how much memory is free when that is little. Nothing can be said when the system itself ends the engine, as Linux does, or when the graphics driver falls over: the client then sees the engine end. (Before 0.56.0 the engine ended without an answer.)
- **Every edit names the revision it was made against.** `edit_apply` and `edit_undo` take `expected_revision`, the tip the client last saw. If the project has moved on, the call is refused with `stale_revision` and the current tip. A `batch_id` makes a retry after a lost reply safe: the same id with the same content returns the first result.
- **A batch is all or nothing.** The `ops` of one `edit_apply` become one revision or none, and one undo reverses them all. An edit of a [linked](linked-clips.md) clip is one of each clip it is linked with (contract 0.50.0): the reply's `ops` list them all. A batch that names both itself does what it says, and nothing twice.
- **The engine refuses; it does not adjust.** A move onto an occupied place, a trim past the source: each is refused with `invalid_op` and nothing changes. A client that drags should keep the drag inside the same bounds and still expect a refusal. The one adjustment is a trim's: level changes and fades it cuts into are shortened, and the commit's `notes` list them.
- **Undo adds a revision.** History only grows. `edit_undo` reverses the newest edit on the branch that has not been undone, or [a whole request](history.md#undoing-a-whole-request). It leaves an edit by another client alone, unless `from` or `to` says so. `can_undo` and `undo_label` do not look at who made the edit. A program with an Undo button for whatever came last passes `from` with the newest step of `history_list` that is an `edit` or a `redo` and not `undone`. `edit_redo` makes the last undone edit again, also as a new revision, with the same operations and the same state hash as the edit had. Edits that one call took back come back with one call, each as a revision of its own: the reply lists them in `redone`, and its `revision` is the last (contract 0.76.0). It works while the undos are the last thing on the branch: after a new edit it fails with `nothing_to_redo`, which is the cue to disable a redo control. Each branch has its own undos and redos. Every entry of `branches` in full `project_status` says what the two would do: `can_undo`, `can_redo`, and `undo_label` and `redo_label` with the label of the edit each would act on, when it has one.
- **Tracks are numbers.** Video and audio tracks are numbered separately from 0; audio goes to 63. A higher video track covers a lower one.

## The operations a timeline needs first

| To do this | Call |
| --- | --- |
| Make or open a project | `project_create`, then `project_status` with `detail: "full"` for the state at any time |
| Bring in a file | `media_import` with a path inside the root; clips refer to the returned `hash` |
| Bring in many files | `media_import_many` with every path in one call: several are read at once |
| Place a clip | `edit_apply` with `add_clip` (`stream` is `video` or `audio`; picture and sound are separate clips). Sound at another rate than the timeline's is resampled by the engine; sound with more than two channels is refused |
| Move it, or change its track | `move_clip` with `start` or `delta_frames`, and `track` |
| Trim an edge | `trim_clip` with `edge` and `to` or `delta_frames` |
| Cut it in two | `split_clip` with `at` or `frame`, and `new_id` for the second half |
| Heal a cut | `join_clips` with `id` and `next` |
| Zoom in on a point someone picked | `set_transform` with `zoom` |
| Scale, turn, place or fade a picture | `set_transform` with any of `x`, `y`, `scale`, `rotation`, `opacity` |
| Remove it | `remove_clip` |
| Mute, label or set the level of a track | `set_track` |
| Set the master level of the mix | `set_master_gain` |
| Reorder tracks | `move_track` with `stream`, `from` and `to` |
| Blur a clip | `add_effect` with `effect: "blur"` and `radius`; `update_effect` and `remove_effect` by its `id` |
| Animate a clip | `set_keyframe` with `property` (`position`, `scale`, `rotation`, `opacity`, or `effect` with `effect` and `param`), `at`, `value` and `ease`; `move_keyframe`, `remove_keyframe`, `clear_keyframes`, `set_keyframes` |
| Dissolve between two clips | `add_transition` with `transition: "dissolve"`, `from`, `to`, `before` and `after`; `update_transition` and `remove_transition` by its `id` |
| Change the canvas size | `set_canvas` with `width` and `height` |
| Change the frame rate or sample rate | `set_timeline_rates` with `frame_rate`, `audio_rate` or both |
| Set how long the piece should be | `set_target_duration` with `duration` or `frames` |
| Name the project | `set_project_name` |
| Step back | `edit_undo` |
| Step forward again | `edit_redo` |
| Read exact boundaries | `timeline_inspect` |
| Show a frame | `render_png` with `frame` |
| Drag something without waiting for the engine | `render_png` with `frame` twice: `without` it, and `only` it. See [editing by hand](#editing-by-hand) |
| Find what is under the pointer | `layer_inspect` with `frame` and no `layer` |
| Draw a layer in the app itself | `asset_read` for its font or SVG |
| Play a range | `render_range` to `.mp4`, or `render_audio` for sound alone |
| Feed a player its sound, window by window | `render_pcm_window` on one pinned revision |
| Decode a player's sound ahead of it | `audio_prewarm` on the same revision |
| List what happened | `history_list` |

`scripts/perf.py` measures the paths a client waits on (imports, a preview frame anywhere in a long file, reads and edits on a 200-clip project, 1080p render) against the budgets in `perf/baseline.json`; run it with `--check --machine <name>` before pushing a change to any of them.

The README lists every operation. `scripts/engine_smoke.py` shows these in order with real arguments.

## Editing by hand

A frame takes too long to draw for a picture to follow a hand. When something is selected, fetch the frame in two parts and move one over the other in the app; send the edit when the hand lets go.

```json
{"name":"render_png","arguments":{"project":"film.toma","output":".app/rest.png","overwrite":true,"frame":90,"without":[{"layer":"title"}]}}
{"name":"render_png","arguments":{"project":"film.toma","output":".app/title.png","overwrite":true,"frame":90,"only":[{"layer":"title"}]}}
```

- `without` gives the whole canvas as if those items were hidden. `only` gives them with their effects, masks, blur and opacity on a transparent background, RGBA with straight alpha, cut to what shows. `region` is the canvas pixels the picture covers. Laid there over the first, the two make the frame, to within 2 of 255 in a channel, as long as nothing else is drawn between or over the items.
- An item is `{"layer": id}` or `{"clip": id}`, a video clip. Without `frame`, layers are drawn at rest. A hidden item stays hidden. With nothing to show, `region` is absent and the picture is one clear pixel.
- The reply to `only` says when that is not so. `between` lists what else is drawn between the items, lowest first: they are then not one picture that can be moved. Fetch them in parts, those below and those above it, and lay everything in order. `above` lists what is drawn over the highest of them: fetch that with `only` too and lay it on top. Both are left out when empty.
- `layer_inspect` with `frame` and no `layer` lists what can be seen, topmost first: `bounds` is the upright box round the outlines, `corners` the item's own box as it is moved, scaled and turned. Test a click against `corners` in that order.

Moving the picture is what the edit will give, except here. Draw the real frame when the hand lets go in every case.

| When | What differs |
| --- | --- |
| Something is drawn over the item: a higher layer or clip, or captions | The app shows the item on top, unless it lays a picture of what `above` lists over it. Captions are in the first picture and not listed |
| `clipped` is true | What lay past the edge of the canvas is not in the picture, so moving it inwards shows a cut edge |
| A text with a motion that has `depth` or `camera` | Its letters are seen from a point fixed on the canvas, so moving it changes how they are spread |
| The move is not whole pixels, or the item is scaled or turned | The app resamples a picture; the engine draws outlines afresh, sharp at any size |
| A clip in a dissolve | Each of the two is drawn past its own edge as in the frame, the one coming in as strongly as the dissolve has it by then. Moving a clip off its cut in time removes the dissolve |
| A clip that filled the canvas, or a layer with `below_track` | Moving it can uncover or hide other things; `without` shows what is behind it |

Effects, effect files and masks of a clip are worked out on its own picture and move with it.

## Windows

The engine is built and tested on Linux. On Windows it has been built with the MSVC toolchain and the smoke test above has passed twice, on Windows 11 with a discrete NVIDIA GPU and FFmpeg on `PATH`: all 25 checks at contract 0.10.0, and all 32 at contract 0.12.0, which adds the cut, join and redo checks. Those runs confirmed three things: result paths take the long `\\?\` form and open normally; FFmpeg is found on `PATH` without configuration; and the discrete GPU is picked. It was picked through Vulkan, not DX12: both are built in on Windows, and adapters are tried discrete first, in the order the system lists them. Set `TOMADA_ADAPTER` to part of an adapter's name to choose another. Not yet tried on Windows: a parent app with no console (the engine starts FFmpeg without a console window, so none should flash), paths with spaces or non-ASCII characters, and a machine with only an integrated GPU.
