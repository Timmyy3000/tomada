# Tomada

A local video editor that agents can use. This package brings its engine to your computer as an [MCP](https://modelcontextprotocol.io) server: your agent cuts, places titles, mixes sound, looks at frames and exports, and every edit can be undone. Projects, footage and rendering stay on your computer.

```sh
npx tomada setup     # connect it to Claude Code or Codex
npx tomada app       # or get the desktop app too
```

`bunx tomada` works the same.

## What you need

- **Windows 11 or 10 (64-bit), a Mac with Apple silicon (macOS 13 or newer), or 64-bit Linux (glibc 2.28 or newer).** Intel Macs aren't supported.
- **Node 20 or newer, or Bun.**
- **A graphics driver:** DirectX 12, Metal or Vulkan. A Linux server without a card can draw with Mesa's software driver (`mesa-vulkan-drivers`), slowly.
- **FFmpeg** with libx264. If your system has none, Tomada offers to download one and checks it first.

## The commands

| | |
|---|---|
| `npx tomada` | The MCP server on standard input and output. It works in the folder it is started in, or in the desktop app's project folders. What follows goes to the engine: `npx tomada --root <folder>`. |
| `npx tomada setup` | Shows what it will change in your agent's settings, asks, and changes only that. `--undo` puts back what was there. |
| `npx tomada ffmpeg` | Says which FFmpeg is used, and offers a download if none will do. |
| `npx tomada app` | Downloads the desktop app from Tomada's GitHub release, checks its hash, installs and opens it. |

`setup` fixes the version it was run with, so nothing changes by itself. To update, run `npx tomada@latest setup`.

For any other MCP client:

```json
{ "mcpServers": { "tomada": { "command": "npx", "args": ["-y", "tomada"] } } }
```

## What it does on your computer

Installing the package runs no scripts. It sends nothing about you or your work anywhere. It downloads only what you agree to: FFmpeg, the desktop app, and the models for cutouts when you first ask for one.

Downloads and the notes for `--undo` are in `%LOCALAPPDATA%\Tomada\npm`, `~/Library/Application Support/Tomada/npm` or `~/.local/share/tomada/npm`.

Tomada is in alpha. It is under the MIT License; FFmpeg is a program of its own under the GNU GPL 3. Source, documentation and bug reports: [github.com/Timmyy3000/tomada](https://github.com/Timmyy3000/tomada).
