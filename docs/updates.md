# Updates from inside the app

When a newer Tomada is out, **Update** is in the top bar, at Home and in a project, and in **Settings > About**. One press does it all: Tomada downloads the installer, checks that we made it, closes, installs it and opens again with your project.

- Tomada looks for a newer version once a day, unless you turn that off in **Settings > About**. It never downloads or installs anything by itself.
- The **x** beside the button puts it off for a week. In Settings it stays.
- A download that breaks off or isn't ours is thrown away. Nothing on your computer has changed then.
- It waits while an export runs, your agent works, or files are being added. If you go on working while it downloads, it asks before it restarts, and also if a message in the chat isn't sent. What you typed in a field is saved first; if it can't be saved, Tomada stays open and says so. Chats end with every restart.
- If Windows doesn't let it install, because of Smart App Control or a rule on the PC, Tomada says so and stays open. It isn't signed with a Windows certificate yet.
- On a Mac, and in a version made without our key, **Update** has your browser download the installer, and Tomada says what to do with it. The same way is there when an update didn't work, but not when the download wasn't ours: then the browser wouldn't get a better one.
- Agents outside Tomada that use its engine go on with the old one until they are started again.
- To go back, install the older version over the newer one. A project you changed in the newer one may not open in it.

## How it is protected

The app asks the release for `latest.json`, which names the version, the installer's address and its signature. It installs only a file signed with our key, for exactly that version. The public half of the key is `plugins.updater.pubkey` in `desktop/src-tauri/tauri.conf.json`. This is not a Windows certificate: SmartScreen and Smart App Control know nothing of it.

The browser's way has no such check, as with the first install: whoever can change a release on GitHub could take `latest.json` away and put another installer there. Windows and macOS then warn as they do for every version of ours.

`.github/workflows/installer.yml` signs the finished installer on a version tag, in a job of its own (`sign`), as soon as the checks before it passed. Nobody is asked, so **a tag `v…` is a release: never push one as a trial.** The installer itself isn't changed. `scripts/update_manifest.py` writes `latest.json`, and refuses a signature made with another key than the one the app asks for.

## The key

A script made the key on a maintainer's own computer. It never showed the key or its password. Neither is in this repository, in a log or in an agent's conversation, and the workflow is the only other place that has them:

- The private half and its password are the secrets `UPDATES_KEY` and `UPDATES_KEY_PASSWORD` of the GitHub environment `updates`. Only version tags (`v*`) can use it.
- The variable `UPDATES_SIGNED` is `yes`. Without it, releases go out unsigned and no installed Tomada can take them by itself.
- The public half is `pubkey` in `desktop/src-tauri/tauri.conf.json`. Everyone may see that one. A test holds it to exactly this key, and fails for a test build's key or address.

**Keep a backup of the key and of its password away from that computer.** If either is lost, no installed Tomada can update itself again: everyone has to install the next version by hand.

The first version with a `pubkey` still has to be installed by hand. The one after it is the first that comes from inside the app.

If the key gets into other hands, make a new one, put its public half into a new version and tell people to install that version by hand. The old key can't be called back.
