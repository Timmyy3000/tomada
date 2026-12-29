# Installing Tomada on Windows (alpha)

Download `Tomada_<version>_x64-setup.exe` from [Releases](https://github.com/Timmyy3000/tomada/releases). It is for
Windows 11, 64-bit: about 170 MB to download and 425 MB installed. Windows 10 should work but hasn't been tested.

`SHA256SUMS.txt` beside it holds the installer's SHA-256, in its first line. Compare it with
`Get-FileHash .\Tomada_<version>_x64-setup.exe` in PowerShell to check the download.

With Node 20 or newer, `npx tomada app` does all of this: it downloads the installer from the same page, compares its
hash, asks, installs Tomada and opens it. To use Tomada from your agent without the app, on Windows, Linux or a Mac with
Apple silicon, see [the npm package](https://www.npmjs.com/package/tomada).

Tomada sends anonymous usage counts and lets agents report problems with it, cleaned of names, but in free text. The app
says so when it first starts, with a switch for each. See [feedback and usage counts](telemetry.md).

## What the installer does

- Installs Tomada for the current user only. It needs no administrator rights and touches no other account.
- Puts the app and the programs it runs in one folder:
  - `tomada-desktop.exe`, the app;
  - `tomada-mcp.exe`, the editing engine, in a release built from the commit in `desktop/engine-pin.json`;
  - `tomada-agent.exe`, the agent host;
  - `ffmpeg.exe` and `ffprobe.exe` (FFmpeg 9.0.2, a GPL build, which the engine uses to read and export media).
    Their license and source notes are in `licenses\`.
- None of them needs the Visual C++ Redistributable. The workflow checks what each one imports.
- The app starts the engine and the agent host from that folder, and the engine uses the ffmpeg there.
  Nothing is looked up on PATH, and a release build ignores the developer overrides.
- Installs Microsoft Edge WebView2 if it is missing. The installer carries Microsoft's small bootstrapper, which
  downloads WebView2, so a machine without it needs an internet connection during setup. Windows 10 and 11 usually
  have WebView2 already.
- Tells Windows about `.toma` files: they show as "Tomada project" with their own icon, and a double-click opens one in
  Tomada, wherever it is. Uninstalling removes this.
- Adds a Start menu entry and an uninstaller (Settings → Apps → Installed apps → Tomada).

To update, press **Update** in the top bar when a newer version is out, or run its installer over the old one. See
[updates](updates.md).

## "Windows protected your PC"

The alpha installer isn't signed, so SmartScreen stops it the first time with "Windows protected your PC" and
"Microsoft Defender SmartScreen prevented an unrecognised app from starting".

1. Select **More info**.
2. Check that the app is `Tomada_<version>_x64-setup.exe` and the publisher is "Unknown publisher".
3. Select **Run anyway**.

Only do this for an installer you downloaded from the project's own Releases page.

## "Smart App Control blocked an app that may be unsafe"

On some Windows 11 PCs, Smart App Control blocks Tomada and offers no way to run it, because Tomada isn't signed yet. We're working on signing it. Until then, Tomada won't run on a PC where Smart App Control is on. You can see whether it's on in **Windows Security > App & browser control > Smart App Control**.

## Where things live

| What | Where |
|---|---|
| The app, engine, agent host and ffmpeg | `%LOCALAPPDATA%\Tomada\` |
| Your projects | `Documents\Tomada\`, or the folder chosen in **Settings > General**; one opened from elsewhere stays where it is |
| Which projects outside it you opened | `%APPDATA%\dev.tomada.desktop\projects.json` |
| Copies of the media you import | `Documents\Tomada\media\` |
| Exported videos and project copies | `Documents\Tomada\exports\`; for a project opened from elsewhere, an `exports` folder beside it |
| Recent projects and session records | `%APPDATA%\Tomada\` |
| Models for cutouts and speech, if you agreed to download them | `%LOCALAPPDATA%\Tomada\models\` |
| Small copies of footage, for busy films | `%LOCALAPPDATA%\Tomada\copies\` |
| The app's WebView data (cache, storage) | `%LOCALAPPDATA%\dev.tomada.desktop\` |

Importing copies a file into `media`, so allow for a second copy of your footage. A file that is already in the
projects folder is used where it is.

## The first start, and the chat

The first time, Tomada asks what you would like to do first: start with your videos, or set up the chat. **Skip** leads
to Home.

The chat uses your own Claude Code or Codex, and your own account with Anthropic or OpenAI. Tomada doesn't install either
one. It shows you the line to install it and the line to sign in, and notices when each is done. You find these steps again
under **Help > Set up the chat** and at the top of **Settings > Chat**. If yours is installed and signed in already, choose **Connect** beside it in
**Settings > Chat**.

### What the chat may do

The chat can do what your Claude Code or Codex can do in a terminal: run commands, write files, open web pages, and use your own MCP servers, skills and instructions. It changes the film itself with Tomada's tools, so you can undo each edit and change it by hand.

Choose beside the model, or in **Settings > Chat**, how much it does without asking:

- **Ask first:** the chat works freely in the project's folder: it can write, change and delete files there without asking. It asks before other commands, before it writes elsewhere, and before it opens a new website. You can answer **Allow**, **Always allow** or **Don't allow**. The question says what "always" is for, as that can be more than the one command. It never asks to edit your film.
- **Full access:** the chat never asks, except once about what a project's folder brings along. It can then change or delete any file on your computer and go online by itself, also when a web page or a file it reads talks it into it.

What you always allowed in Claude Code is listed in **Settings > Chat**, where you can take it back. Codex keeps what you always allow in its own settings. Codex searches the web at OpenAI, as you have set it in Codex, without asking. On Windows, Codex asks before every command until its own sandbox is set up. The chat offers that at such a question and in **Settings > Chat**: Codex then adds two Windows accounts in which its commands run shut in, and firewall rules that keep them offline until you allow it. It also writes `sandbox = "elevated"` under `[windows]` in your Codex settings (`config.toml` in the `.codex` folder), which counts for all your work with Codex. Windows asks for your permission.

If the project's folder, or one above it, brings settings or instructions for Claude Code or Codex, the chat asks once whether to use them. They can start programs, so say yes only if you know who made them.

## Uninstalling

Uninstall Tomada from Settings → Apps → Installed apps, or run `uninstall.exe` in the install folder. It removes the
app, the engine, the agent host, ffmpeg, the Start menu entry and the uninstaller itself. It also removes the small copies
of your footage that keep busy films playing (`%LOCALAPPDATA%\Tomada\copies\`, up to 512 MB). An update keeps them.

It keeps:
- your projects and their media;
- recent projects and session records (`%APPDATA%\Tomada\`);
- models for cutouts and speech (`%LOCALAPPDATA%\Tomada\models\`);
- the rendered frames beside your projects (`.tomada-cache` in each folder), which you can delete.

The install folder stays as long as anything else is in it.

The uninstaller offers to "Delete the application data". That removes only the WebView data folder
(`%LOCALAPPDATA%\dev.tomada.desktop\`, plus `%APPDATA%\dev.tomada.desktop\` if it exists). Projects, session
records and models stay either way.

## How the installer is built

GitHub Actions builds it with the **Installer** workflow (`.github/workflows/installer.yml`): on every push to `main`, `next`
and `release/**`, on `feat/**` and `ui2/**` when the branch itself changed what goes into it, and by hand on any branch: **Run
workflow** on the workflow's page. The installer is the `tomada-windows-installer` artifact of that run. What goes into it is
the list `PATHS` in `scripts/installer_plan.py`; a change to the app's pages alone isn't among it.

An installer from `next` or another branch has the engine of its own commit, and that engine sends no usage counts or
feedback. `main`, `release/**` and version tags take the engine that `desktop/engine-pin.json` names, and stop when it isn't
the same as the commit's own (`scripts/engine_pin.py`).

To release a version, set it in `desktop/src-tauri/tauri.conf.json`, `desktop/src-tauri/Cargo.toml` and
`desktop/package.json`, name the commit it starts from in `desktop/engine-pin.json`, write `docs/releases/v<version>.md`,
push a `release/**` branch, and when its Installer run is
green push the tag `v<version>` on the same commit. The workflow then puts that run's installer and `SHA256SUMS.txt` on a
**draft** release: the same file that was built and can be tried before the tag. If that commit has no green run on a
release branch, the tag builds the installer itself. It never publishes a release, and never changes one that is
published.

The Mac's `.dmg` goes on the same draft when the **Mac app** workflow has built and tried it on the release branch, at the
same commit. `SHA256SUMS.txt` then has a second line for it. The release doesn't wait for a Mac: if that run isn't green,
the draft has Windows alone, and the job **mac-file** says why. To add the Mac afterwards, while the release is still a
draft: open the Mac run, choose **Re-run failed jobs**, and when it's green, start the job **mac-file** of the tag's
Installer run again.
