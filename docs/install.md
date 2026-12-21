# Installing Tomada on Windows (alpha)

The alpha installer is `Tomada_<version>_x64-setup.exe`. GitHub Actions builds it with the **Installer** workflow
(`.github/workflows/installer.yml`): run it by hand, push a `v*` tag, or change what goes into it. A tag must be `v` and the app's version in `desktop/src-tauri/tauri.conf.json` (`v0.0.0` today), or the job stops. It is the
`tomada-windows-installer` artifact of that run.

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
- Adds a Start menu entry and an uninstaller (Settings → Apps → Installed apps → Tomada).

The alpha has no automatic updates. To update, run a newer installer over the old one.

## "Windows protected your PC"

The alpha installer isn't signed, so SmartScreen stops it the first time with "Windows protected your PC" and
"Microsoft Defender SmartScreen prevented an unrecognised app from starting".

1. Select **More info**.
2. Check that the app is `Tomada_<version>_x64-setup.exe` and the publisher is "Unknown publisher".
3. Select **Run anyway**.

Only do this for an installer you downloaded from the project's own GitHub Actions run.

## Where things live

| What | Where |
|---|---|
| The app, engine, agent host and ffmpeg | `%LOCALAPPDATA%\Tomada\` |
| Your projects (the default workspace) | `Documents\Tomada Test\` |
| Recent projects and session records | `%APPDATA%\Tomada\` |
| Speech models for captions | `%LOCALAPPDATA%\Tomada\models\` |
| The app's WebView data (cache, storage) | `%LOCALAPPDATA%\dev.tomada.desktop\` |

Agent turns use your own Claude Code or Codex, installed and signed in as usual. Tomada doesn't install either one.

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
