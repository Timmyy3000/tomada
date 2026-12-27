# Tomada

Tomada is a local video editor that agents can use. This package connects it to Claude Code, Codex or any other [MCP](https://modelcontextprotocol.io) client. Your agent cuts, places titles, mixes sound, looks at frames and exports a video, and you can undo every edit. Projects, footage and rendering stay on your computer.

It's an early alpha, for **Windows and Linux, 64-bit**, and **Macs with Apple silicon** (M1 or newer). It doesn't run on Intel Macs. The Mac version is new and has mostly been tried on test machines.

```sh
npx tomada setup
```

Run it in your own folder, not in a project from somebody else ([why](#run-npx-outside-of-folders-from-others)). It connects Tomada to your agent. Then open the agent in a folder with a video and ask: "Use Tomada to cut the first two seconds and show me a frame."

`bunx tomada setup` works the same way.

**Did you run `setup` with 0.7.1 or older? Run `npx tomada@latest setup` once more.** Until then your agent starts Tomada through `npx` in the project's folder, and a folder from somebody else can put its own program in the way.

Your agent can ask Tomada's own guide how to do things (the tool `guide`). The same text is in [Tomada for agents](https://github.com/Timmyy3000/tomada/blob/main/docs/agent-guide.md), also for when something is in the way before Tomada runs.

Tomada sends anonymous usage counts and lets your agent report problems with Tomada. Reports are cleaned of names and paths, but are free text. `setup` says so, and nothing is sent before. [What is sent, and how to turn it off](https://github.com/Timmyy3000/tomada/blob/main/docs/telemetry.md)

## The commands

| Command | What it does |
|---|---|
| `npx tomada setup` | Connects Tomada to Claude Code and Codex, whichever you have. It shows the change and asks first. |
| `npx tomada setup --print` | For another MCP client: prints the entry for its settings. |
| `npx tomada app` | Windows: downloads the desktop app, checks it, installs it and opens it. It asks first. On a Mac it installs nothing and says where to download the app. |
| `npx tomada` | Starts the MCP server by hand, for a trial. After `setup` your agent starts the engine without this command. It works in the folder it's started in, and in the desktop app's project folders if you use the app. `--root <folder>` names another. |

`npx tomada ffmpeg` says which FFmpeg is used and offers a download if you need one. `npx tomada help` lists everything.

For another MCP client:

```sh
npx tomada setup --print
```

This prints the entry to put into the client's settings, as JSON, and changes no settings itself. Like `setup`, it copies the engine to Tomada's own folder, and the entry names it and FFmpeg by their whole paths, so your client doesn't go through `npx`. Print it again after an update, or after you moved or removed FFmpeg. Add `--root <folder>` to name the folder with your videos and projects: without it, Tomada works in the folder your client starts it in. If your client uses another format, take the command, its arguments and the two variables from it.

## Run npx outside of folders from others

`npx` reads the folder it's started in, before Tomada begins: a `tomada` package in its `node_modules` runs in place of the real one, and its `.npmrc` can name another registry or a file to run. `bunx` takes a package from there too, and Bun reads `bunfig.toml` and `.env`. This is how npm and Bun work, and Tomada can't prevent it. So run the commands on this page in your home folder, for example. If your agent offers to run one in a project, run it yourself elsewhere.

What `setup` gives your agent is safe from this. The agent starts a copy of Tomada's engine by its whole path, and FFmpeg by its whole path, with no `npx`, Bun or Node in between.

On Linux, one thing is left that Tomada can't change: an empty or relative entry in your own `LD_LIBRARY_PATH` makes the system look for libraries in the folder a program is started in.

## What you need

- Windows 10 or 11, macOS 13 or newer on Apple silicon, or Linux with glibc 2.28 or newer (not Alpine)
- Node 20 or newer
- A graphics driver: DirectX 12 on Windows, Metal on a Mac, Vulkan on Linux. A server without a graphics card can use Mesa's software driver (`mesa-vulkan-drivers`), but it's slow.

## What it downloads

Installing the package runs no scripts. These come later, and only if you agree:

- **FFmpeg 9.0.2**, if your system has none that will do: 115 MB on Windows, 57 MB on a Mac, 67 MB on Linux. It comes from [gyan.dev](https://www.gyan.dev/ffmpeg/builds/) or [Martin Riedl's build server](https://ffmpeg.martin-riedl.de), and is checked against a hash in this package. It's a separate program under the GNU GPL 3. The build for Linux also has parts that are not free (`--enable-nonfree`), so nobody may pass it on: your computer downloads it from its maker, and Tomada doesn't distribute it. An FFmpeg from your system's packages does as well.
- **The desktop app**, on Windows, if you run `npx tomada app`: from [Tomada's releases on GitHub](https://github.com/Timmyy3000/tomada/releases), checked the same way.
- **For cutouts,** if you ask your agent to cut out a person or thing: the models and ONNX Runtime, the program that runs them, together about 140 MB. They come from Hugging Face, GitHub and PyPI, and each file is checked against its hash. They go to `%LOCALAPPDATA%\Tomada\models` on Windows, `~/Library/Application Support/Tomada/models` on a Mac and `~/.local/share/tomada/models` on Linux.

Tomada sends no usage data. Your agent sends its provider what it reads and sees, as it always does.

## What it changes, and how to undo it

`setup` copies the engine to Tomada's own folder, named below, and adds one MCP server called `tomada` to your user settings: `~/.claude.json` for Claude Code, `~/.codex/config.toml` for Codex. Everything else in them stays. If you already had a server called `tomada`, it asks before replacing it.

```sh
npx tomada setup --undo
```

This removes the server and the copy of the engine again, or puts back the server that was there. A copy that is still running stays, and the command says so; the next `setup` or `setup --undo` removes it. If you changed the entry since, it's left alone. Before it replaces an entry, `setup` checks that it can put it back exactly, and refuses if it can't. Claude Code lets an earlier entry be put back only from an ordinary terminal, not by an agent.

A copy that `setup --print` gave to another client stays through every `setup`. Only `setup --undo` without an agent's name removes it. It says so and asks first, unless you add `--yes`. Take the entry out of that client before.

The copy of the engine (30 to 40 MB), FFmpeg and the notes for undo are in `%LOCALAPPDATA%\Tomada\npm` on Windows, `~/Library/Application Support/Tomada/npm` on a Mac and `~/.local/share/tomada/npm` on Linux. Delete that folder after the undo to remove them, and the `models` folder named above to remove what cutouts downloaded. On Windows the desktop app is removed under **Settings > Apps**; on a Mac, drag it from Applications to the Trash. In the folders you work in, Tomada keeps finished frames in `.tomada-cache`, which you can delete at any time.

`setup` keeps to the version you ran it with, and to the FFmpeg it found. To update, or after you moved or removed FFmpeg, run `npx tomada@latest setup`. Agents that are open go on with the old version until you start them again.

## Known limits

- The Windows programs aren't signed yet. Where Smart App Control is on, Windows blocks them.
- `npx tomada app` doesn't install the Mac app yet. You download it from [Tomada's releases](https://github.com/Timmyy3000/tomada/releases). It's an early test that Apple hasn't checked, so macOS stops it the first time. How to allow it, and what is known not to work, is in the [Mac guide](https://github.com/Timmyy3000/tomada/blob/main/docs/mac.md).
- There's no desktop app for Linux.
- Projects made with a newer version may not open in an older one.
- On a computer without a graphics card, rendering is slow.

## Problems

Please [open an issue](https://github.com/Timmyy3000/tomada/issues/new?template=bug_report.yml) with your system, the output of `npx tomada --version`, and what you or your agent did.

[Source and documentation](https://github.com/Timmyy3000/tomada). Tomada is under the MIT License. The licenses of the libraries inside the engine are in its package, in the folder `licenses`.
