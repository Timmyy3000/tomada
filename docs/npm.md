# The npm packages

[`tomada`](https://www.npmjs.com/package/tomada) brings the engine to an agent with one command. The engine itself is in a package for each system, `@tomada/win32-x64`, `@tomada/darwin-arm64` and `@tomada/linux-x64`, of which npm installs the one that fits. `npm/build.mjs` makes them all; the version is the app's, from `desktop/src-tauri/tauri.conf.json`.

## What setup gives an agent

An agent starts its servers in the project's folder, which can come from anyone, and `npx`, `bunx`, Bun and Node all take something from there. So `tomada setup` copies the engine out of the npm package to `engine-<version>` in Tomada's npm folder (`home()` in `npm/tomada/lib/system.js`), and the agent's settings name that program and FFmpeg by their whole paths. Nothing else runs at start.

- The copy is compared with the package's engine and started once before it gets its name and before any settings change, so half a copy, or an engine that doesn't run here, is never given to an agent.
- Each version has a folder of its own. The next `setup` removes those that neither an agent's settings nor a note for undo names, except the one it just replaced and any that is running. `setup --undo` removes them all, except one that is running, which it names. If an agent's settings can't be read, both leave the copies and say so.
- `setup --print` makes the same copy and prints the entry for another MCP client. Where that ends up can't be seen, so `setup.json` notes that it was printed: no `setup` removes that copy, and `setup --undo` without an agent's name asks first.
- The notes for undo (`setup.json`) are kept for each settings file, so `CLAUDE_CONFIG_DIR` or `CODEX_HOME` can name a second one.
- A message that an agent can read never tells it to run `npx`: it says to ask the person, outside the project's folder.
- `npm/test/planted.mjs` starts what `setup` wrote in a folder full of planted files.

## With every release

1. **Publish the app's release on GitHub first,** and have `main` on its commit. The package names the installer with its hash.
2. **Make and try the packages:** Actions > **npm package** > Run workflow, on `main`. It builds the engine at the pin (`desktop/engine-pin.json`), as the apps have it, for each system, packs it, and tries the packages on clean Windows, Mac and Linux machines: a first edit with `npx` and `bunx`, `setup` and its undo with the real Claude Code and Codex, and `tomada app`.
3. **Publish them:** when that run is green, Actions > **Publish to npm** > Run workflow, on `main`, with the number of that run (the last part of its address) and the version. The owner approves it. It publishes the same files, the engines first and `tomada` last. If it breaks off, start it again: what is on npm already is left out.
4. **Look:** `npx tomada@latest --version` says the new version.

A published version can't be changed or used again. To repair the packages alone, give `npm/build.mjs` a `--version` of its own in the workflow.

## How publishing is allowed

npm trusts the workflow `npm-publish.yml` of this repository, in the environment `npm`, for each package (npm's "trusted publisher"). So there is no token to keep, and npm shows from which commit a version was made. The environment runs on `main` alone and asks the owner first. A new package, for another system, has to be published once by hand before npm can trust a workflow for it.

npm forgets a trusted publisher that hasn't published anything within two days of being set up. So set it up right before a release. The owner does it on npmjs.com, signed in with two factors, for each package: **Settings > Trusted Publisher > GitHub Actions**, with

| Field | Value |
|---|---|
| Organization or user | `Timmyy3000` |
| Repository | `tomada` |
| Workflow filename | `npm-publish.yml` |
| Environment name | `npm` |
| Allowed actions | also `npm publish` |
