![Tomada](docs/tomada.png)

<p align="center">
  <a href="https://tomada.video/">Website</a> ·
  <a href="https://tomada.video/#demo">Watch the demo</a> ·
  <a href="#download">Download</a> ·
  <a href="docs/examples.md">Examples</a> ·
  <a href="docs/reference.md">Engine reference</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

# Video editing for AI agents

Tomada gives an AI agent a timeline it can edit. It can cut footage, mix audio, animate titles and render a preview. Each edit stays in the project, so you can change your mind without starting over.

> Show the screen recording six frames earlier. Keep the interview audio exactly where it is. Save both cuts so I can compare them.

That’s the edit in the [first cut example](scripts/first_cut.py). Tomada branches from the original cut, moves the insert and checks that the audio in both versions matches sample for sample.

This repository contains the **editing engine**, a local **MCP server**, a **Rust SDK** and the **[desktop app](desktop/README.md)** built on them.

## Download

The desktop app is in alpha for Windows 11, 64-bit. Windows 10 should work but hasn’t been tested. Get the installer from [Releases](https://github.com/Timmyy3000/tomada/releases), where each version lists what works and its known limits.

You can edit by hand, or ask an agent to do it. The agent uses your own Claude Code or Codex: Tomada shows you step by step how to set it up, on its first start or under **Help > Set up the chat**. The installer isn’t signed yet, so Windows asks before running it. The [install guide](docs/install.md) shows that step, what gets installed and how to remove it.

There’s an early test version for Macs with Apple silicon. The [Mac guide](docs/mac.md) shows how to install and open it. There’s no Linux app yet.

## Use it from your agent, without the app

On Windows, Linux (both 64-bit) and Macs with Apple silicon, one command connects Tomada to Claude Code or Codex. Run it in your own folder, not in a project from somebody else, because `npx` takes settings and programs from the folder it's started in. It shows the change first, and `--undo` takes it back:

```sh
npx tomada setup
```

If you ran it with 0.7.1 or older, run it once more: your agent then starts Tomada without `npx`. For another MCP client, `npx tomada setup --print` prints the entry for its settings. It needs Node 20 or newer. The [package's page](https://www.npmjs.com/package/tomada) says what it downloads and changes.

## Try the engine locally

The example generates its own footage and drives the engine over the Model Context Protocol (MCP). You can run it without an AI account or your own media.

You’ll need Rust 1.91.1, a C compiler, Python 3, FFmpeg and ffprobe, plus a graphics adapter that supports Vulkan, DX12 or Metal. A software adapter such as Mesa llvmpipe works too. See [build requirements](docs/development.md#build-and-test) for codec details.

```sh
git clone https://github.com/Timmyy3000/tomada.git
cd tomada
cargo build --locked --bin tomada-mcp --example make_media
python3 scripts/first_cut.py --server target/debug/tomada-mcp \
  --make-media target/debug/examples/make_media --root out/first-cut
```

<details>
<summary>Windows PowerShell</summary>

After the Cargo build, run the example with the Windows executable names.

```powershell
py scripts\first_cut.py --server .\target\debug\tomada-mcp.exe --make-media .\target\debug\examples\make_media.exe --root out\first-cut
```

</details>

Open `v1.mp4` and `v2.mp4` in `out/first-cut` to compare the cuts. Both versions live in `cut.toma`. Use a fresh output directory to run the example again.

## Connect your agent

Create a workspace folder for your projects and media. Add the following server entry to your MCP client, replacing both paths with absolute paths on your machine.

```json
{
  "mcpServers": {
    "tomada": {
      "command": "/absolute/path/to/tomada/target/debug/tomada-mcp",
      "args": ["--root", "/absolute/path/to/workspace"]
    }
  }
}
```

The server communicates over standard input and output. On Windows, use `tomada-mcp.exe`. For clients with a different configuration format, see [connecting to the engine](docs/engine-process.md). How to work with it is in [Tomada for agents](docs/agent-guide.md), which a connected agent also gets from the tool `guide`.

## What you can edit

| Task | How Tomada handles it |
| --- | --- |
| Cut a conversation | Find quiet stretches, trim clips and keep dialogue in sync across cuts. [Audio guide](docs/audio.md) |
| Mix a soundtrack | Lower music under speech, adjust a single word or measure loudness across the full mix. [Mixing and levels](docs/audio.md) |
| Animate a shot | Set keyframes for framing, rotation, opacity or blur. Add a dissolve across a cut. [Effects and transitions](docs/effects-keyframes-transitions.md) |
| Caption a video | Add and style cues, burn them into the picture, export SRT or WebVTT. [Captions](docs/captions.md) |
| Build titles | Edit [multilingual text and SVG paths](docs/editable-type.md), then [animate individual letters or strokes](docs/motion.md). |
| Find what is said | Every word of a recording with its time, written down on your own computer. [Speech](docs/speech.md) |
| Review another cut | Branch from a saved revision, compare frames and audio, or undo a batch of edits. [Project history](docs/history.md) |
| Hand off an edit | Render a video or export a cuts-only OpenTimelineIO timeline with a report of what changed or was omitted. [Export limitations](docs/reference.md#export) |

## Working with projects

A `.toma` file is a SQLite database containing the timeline, edit history and embedded assets. Video and audio stay in their original files. **Keep linked media with the project when moving it.** Tomada checks file contents so it can flag missing or changed footage.

For integration work, start with the [MCP tools and Rust SDK](docs/reference.md#operations). For development, see the [test guide](docs/development.md), [rendering and caching](docs/incremental-rendering.md) and [fixture credits and licences](docs/development.md#fixtures-and-licences).

## Feedback and usage counts

Tomada sends anonymous usage counts, and lets agents report problems with Tomada. Reports are cleaned of names and paths, but are free text. There is a notice before anything is sent, and you can turn each off. [What is sent, and how to turn it off](docs/telemetry.md)

## Community

See the [contribution guide](CONTRIBUTING.md) to report a bug, suggest an edit or send a pull request. Read the [Code of Conduct](CODE_OF_CONDUCT.md) and [security policy](SECURITY.md).

## License

Tomada is available under the [MIT License](LICENSE). The apps for Windows and Mac also carry FFmpeg as separate programs, under the GNU GPL version 3; the [release notes](docs/releases/v0.9.10.md#licenses) link its source. The bundled [test fonts](docs/development.md#fixtures-and-licences) retain their SIL Open Font Licenses.
