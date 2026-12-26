# Updates from inside the app

When a newer Tomada is out, **Update** is in the top bar, at Home and in a project, and in **Settings > About**. One press does it all: Tomada downloads the installer, checks that we made it, closes, installs it and opens again with your project.

- Tomada looks for a newer version once a day, unless you turn that off in **Settings > About**. It never downloads or installs anything by itself.
- The **x** beside the button puts it off for a week. In Settings it stays.
- A download that breaks off or isn't ours is thrown away. Nothing on your computer has changed then.
- It waits while an export runs, your agent works or a change isn't saved, and then asks you to restart.
- If Windows doesn't let it install, because of Smart App Control or a rule on the PC, Tomada says so and stays open. It isn't signed with a Windows certificate yet.
- On a Mac, and in a version made without our key, **Update** has your browser download the installer, and Tomada says what to do with it. The same way is there when an update didn't work, but not when the download wasn't ours: then the browser wouldn't get a better one.
- Agents outside Tomada that use its engine go on with the old one until they are started again.
- To go back, install the older version over the newer one. A project you changed in the newer one may not open in it.

## How it is protected

The app asks the release for `latest.json`, which names the version, the installer's address and its signature. It installs only a file signed with our key, for exactly that version. The public half of the key is `plugins.updater.pubkey` in `desktop/src-tauri/tauri.conf.json`. This is not a Windows certificate: SmartScreen and Smart App Control know nothing of it.

`.github/workflows/installer.yml` signs the finished installer on a version tag, in a job of its own (`sign`), after a person says yes. The installer itself isn't changed. `scripts/update_manifest.py` writes `latest.json`.

## Making the key, once

A maintainer does this by hand, on their own computer. No script, workflow or agent makes the key, sees it or stores it.

1. Open PowerShell and run this. It asks for a password twice; let your password manager make a long one and keep it there.

   ```powershell
   npx @tauri-apps/cli@2.13.1 signer generate -w "$HOME\tomada-updates.key"
   ```

2. Copy `tomada-updates.key` to a USB stick, and keep the stick somewhere else than the computer. **If the key or its password is lost, no installed Tomada can update itself again:** everyone has to install the next version by hand.
3. On GitHub, open **Settings > Environments > New environment** and call it `updates`. Turn on **Required reviewers** and add yourself. Under **Deployment branches and tags**, choose **Selected branches and tags** and add the tag rule `v*`.
4. In that environment, add two secrets. `UPDATES_KEY` is everything in the file, which this copies: `Get-Content "$HOME\tomada-updates.key" -Raw | Set-Clipboard`. `UPDATES_KEY_PASSWORD` is the password.
5. Delete `tomada-updates.key` from the computer and copy something else, so the key isn't in the clipboard any more.
6. Hand over what is in `tomada-updates.key.pub`. Everyone may see that one. It goes into `pubkey`.
7. Under **Settings > Secrets and variables > Actions > Variables**, add `UPDATES_SIGNED` with the value `yes`. From the next version tag on, GitHub asks you before it signs.

The first version with a `pubkey` still has to be installed by hand. The one after it is the first that comes from inside the app.

Whoever can sign in to GitHub as a reviewer can say yes. To keep the key off GitHub altogether, skip steps 3 to 5 and 7, sign each installer on your own computer with `signer sign --app-version`, run `scripts/update_manifest.py`, and add `latest.json` to the release by hand.

If the key gets into other hands, make a new one, put its public half into a new version and tell people to install that version by hand. The old key can't be called back.
