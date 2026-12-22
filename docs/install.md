# Installing Tomada on Windows (alpha)

Download `Tomada_<version>_x64-setup.exe` from [Releases](https://github.com/Timmyy3000/tomada/releases). It is for
Windows 11, 64-bit: about 124 MB to download and 390 MB installed. Windows 10 should work but hasn't been tested.

`SHA256SUMS.txt` beside it holds the installer's SHA-256. Compare it with
`Get-FileHash .\Tomada_<version>_x64-setup.exe` in PowerShell to check the download.

## What the installer does

- Installs Tomada for the current user only. It needs no administrator rights and touches no other account.
- Puts the app and the programs it runs in one folder:
  - `tomada-desktop.exe`, the app;
  - `tomada-mcp.exe`, the editing engine, built from the commit in `desktop/engine-pin.json`;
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

The alpha has no automatic updates. To update, run a newer installer over the old one.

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
| Speech models for captions | `%LOCALAPPDATA%\Tomada\models\` |
| The app's WebView data (cache, storage) | `%LOCALAPPDATA%\dev.tomada.desktop\` |

Importing copies a file into `media`, so allow for a second copy of your footage. A file that is already in the
projects folder is used where it is.

## Connecting the agent

The agent uses your own Claude Code or Codex. Tomada doesn't install either one. Install one and sign in to it, then open
**Settings > Providers** in Tomada and select **Connect** beside it.

## Uninstalling

Uninstall Tomada from Settings → Apps → Installed apps, or run `uninstall.exe` in the install folder. It removes the
app, the engine, the agent host, ffmpeg, the Start menu entry and the uninstaller itself.

It keeps:
- your projects and their media;
- recent projects and session records (`%APPDATA%\Tomada\`);
- speech models (`%LOCALAPPDATA%\Tomada\models\`). The install folder stays as long as anything else is in it.

The uninstaller offers to "Delete the application data". That removes only the WebView data folder
(`%LOCALAPPDATA%\dev.tomada.desktop\`, plus `%APPDATA%\dev.tomada.desktop\` if it exists). Projects, session
records and models stay either way.

## Signing a release

GitHub's installer isn't signed, and Windows 11 PCs with Smart App Control on don't start an unsigned Tomada at all. The
signing happens on a person's own PC, after the draft is there and before it is published:

1. Sign in to SimplySign Desktop with the code from the phone.
2. In this repository's folder run
   `powershell -ExecutionPolicy Bypass -File scripts\signing\sign-release.ps1 -Tag v<version>`.
3. Install Tomada once from the draft, then publish it.

The command takes the *signing kit* of the run that built the draft's installer: the same files, the script and NSIS. It
signs every program and library, the uninstaller and the installer, each with a timestamp, unpacks the result, and fails
unless every program in it is signed. Only then does it replace the draft's files, and only on a draft. The signed
installer has another SHA-256 than the unsigned one; the programs in it differ only by their signatures. It needs the
Windows SDK's signing tools and `gh auth login`. Don't run the tag's workflow again afterwards: it would put the unsigned
installer back on the draft.

No key and no sign-in is on GitHub. On every push to `main` the same scripts are tried there with a certificate made on
the spot, which nothing trusts. The files the engine downloads later for cutouts aren't part of the installer: ONNX
Runtime and DirectML are signed by Microsoft, and the models are data, not programs.

## How the installer is built

GitHub Actions builds it with the **Installer** workflow (`.github/workflows/installer.yml`): on every push to `main` and
`release/**`, on other branches when what goes into it changes, and by hand. The installer is the
`tomada-windows-installer` artifact of that run. A feature branch's is larger, because it is compressed faster.

To release a version, set it in `desktop/src-tauri/tauri.conf.json`, `desktop/src-tauri/Cargo.toml` and
`desktop/package.json`, write `docs/releases/v<version>.md`, push a `release/**` branch, and when its Installer run is
green push the tag `v<version>` on the same commit. The workflow then puts that run's installer and `SHA256SUMS.txt` on a
**draft** release: the same file that was built and can be tried before the tag. If that commit has no green run on a
release branch, the tag builds the installer itself. It never publishes a release, and never changes one that is
published.
