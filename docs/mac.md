# Tomada for Mac: an early test version

It's for Macs with **Apple silicon** (M1 or newer) and **macOS 13 or newer**. It doesn't run on Macs with an Intel chip. To check, choose **Apple menu > About This Mac** and look for "Apple M" beside **Chip**.

So far it has only been tried on GitHub's test machines, never on a Mac on someone's desk. Your report helps a lot.

## Install it

Tomada isn't signed with an Apple developer account yet, so macOS stops it the first time. You allow it once for each version.

1. Open the downloaded `.dmg` and drag **Tomada** onto **Applications**.
2. Open Tomada from your Applications folder. macOS says **"Tomada" Not Opened** and that Apple could not verify it. Click **Done**, not **Move to Trash**.
3. Open **System Settings > Privacy & Security** and scroll down to **Security**. Beside **"Tomada" was blocked to protect your Mac**, click **Open Anyway**.
4. macOS asks once more. Click **Open Anyway** again, then confirm with your password or Touch ID.

If **Open Anyway** isn't there, open Tomada again first. The button goes away after a while.

macOS may also ask whether Tomada can use your Documents folder. Allow it: your projects are in **Documents > Tomada**.

Only do this with the file from [Tomada's releases](https://github.com/Timmyy3000/tomada/releases). `shasum -a 256` followed by the file's path in Terminal shows its SHA-256, to compare with the one in the release notes.

`npx tomada app` doesn't install Tomada on a Mac yet. It only says where to download it.

## The first start, and the chat

The first time, Tomada asks what you would like to do first: start with your videos, or set up the chat. **Skip** leads to Home.

The chat uses your own Claude Code or Codex. Tomada shows you the line to install it and the line to sign in, and notices when each is done. You find these steps again in the menu bar under **Help > Set Up the Chat…** and at the top of **Settings > Chat**. If you have it already, from its own installer, Homebrew or npm, choose **Settings > Chat > Connect**. What the chat may do, and when it asks, is in the [install guide](install.md#what-the-chat-may-do).

## If the picture stays black

On GitHub's test machines with macOS 26 and 27 the live preview showed no picture. We think that's down to those machines, but we can't be sure yet. If you see a black picture while a film plays, open **Settings > General** and turn off **Live preview**. The film then shows, and exports aren't affected. Please [tell us](#report-a-problem), whichever way it goes.

## Known not to work

- Tomada can't install a new version by itself. **Update** in the top bar downloads it. Close Tomada, drag the new one onto **Applications**, in place of the old one, and allow it again.
- There is no version for Intel Macs.
- If dragging Tomada onto **Applications** does nothing, select Tomada in the window, press Command-C, open your Applications folder and press Command-V.
- **Settings** has no **Monitoring** page.
- Thumbnails of projects on the start page can be missing.
- What applies to every system is in the [release notes](https://github.com/Timmyy3000/tomada/releases).

## Report a problem

In Tomada, choose **Help > Report a Problem…**. It opens a form on GitHub with your Tomada version, macOS version and Mac model filled in. You need a GitHub account. Nothing is sent until you submit it.

Please add what you did, what you expected and what happened, and drag in the log: **Help > Show Log** shows it in Finder. It says what the app did and when, and never the names of your files or words from your projects.

If Tomada doesn't open at all, use [this form](https://github.com/Timmyy3000/tomada/issues/new?template=bug_report.yml) and write down your macOS version and Mac model from **About This Mac**. The log is at `~/Library/Logs/dev.tomada.desktop/tomada.log`.

## Remove it

Drag Tomada from Applications to the Trash. Your projects stay in **Documents > Tomada**. The app's own data is in `~/Library/Application Support/Tomada`, `~/Library/Application Support/dev.tomada.desktop`, `~/Library/WebKit/dev.tomada.desktop`, `~/Library/Caches/dev.tomada.desktop` and `~/Library/Logs/dev.tomada.desktop`.

## How it is built

`.github/workflows/mac-app.yml` builds the `.dmg` on an Intel Mac, for Apple silicon, on every release branch and by hand. It takes the same engine as the Windows installer: for a release the pinned one, else the commit's own. Then it tries the file on a clean Mac (`desktop/scripts/mac-try.sh`): install, open, play, export, close and open again, with both agents installed. The files are the run's artifacts `tomada-mac` and `tomada-mac-trial`. The app carries the engine, the agent host and FFmpeg 9.0.2 (GPL 3, a program of its own; its notes are inside the app under `Contents/Resources/licenses`).

Making a 3D shot (`shot_make`) shuts Blender in with a `sandbox-exec` profile built on the system's own `bsd.sb` and `system.sb`, which Apple changes between releases. `.github/workflows/shots.yml` draws a real scene and proves the walls hold on two macOS versions: 15 and 26 (the current release and the newest). GitHub no longer offers a macOS 14 runner, so the walls were tried on 15 and 26 but not on older macOS; versions in between, and newer ones, aren't tried either. Where the profile can't be built or Blender won't start under it, `shot_make` refuses in plain words rather than drawing a scene unconfined.

Without an Apple developer account the app is signed "ad hoc", which proves that it wasn't damaged but not who made it. The workflow signs and notarises properly as soon as an environment called `mac-signing` has these secrets, which only `main`, release branches and version tags can read:

| Secret | What it is |
|---|---|
| `APPLE_CERTIFICATE` | The "Developer ID Application" certificate with its key as a `.p12` file, in base64 |
| `APPLE_CERTIFICATE_PASSWORD` | The password of that file |
| `APPLE_SIGNING_IDENTITY` | The certificate's name, "Developer ID Application: … (…)" |
| `APPLE_API_ISSUER`, `APPLE_API_KEY` | The issuer and the ID of an App Store Connect key that may notarise |
| `APPLE_API_KEY_P8` | The text of that key's `.p8` file |
