#!/usr/bin/env node
/**
 * Makes the npm packages: `tomada`, and one for each system with its engine.
 *
 *   node npm/build.mjs --out npm/dist --engine win32-x64=<tomada-mcp.exe> --engine darwin-arm64=<tomada-mcp> \
 *     --app win32-x64=<the installer> --app darwin-arm64=<the .dmg>
 *
 * The version is the app's (desktop/src-tauri/tauri.conf.json), or --version for a repair of the packages alone. An app
 * is only named with its hash, size and address in the release of that version: --app reads the file the release has.
 * --app-from <address> names another place for them, for a trial. --by-hand <system>=<file> is for an app that the release
 * has but that `tomada app` doesn't install: it says where to download it.
 */
import { createHash } from "node:crypto";
import { chmodSync, cpSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const NPM = dirname(fileURLToPath(import.meta.url));
const REPO = dirname(NPM);
const text = { type: "string" };
const { values } = parseArgs({ options: { out: text, version: text, "app-from": text, engine: { ...text, multiple: true, default: [] }, app: { ...text, multiple: true, default: [] }, "by-hand": { ...text, multiple: true, default: [] } } });
const appVersion = JSON.parse(readFileSync(join(REPO, "desktop/src-tauri/tauri.conf.json"), "utf8")).version;
const version = values.version ?? appVersion;
const out = resolve(values.out ?? join(NPM, "dist"));
const write = (file, what) => writeFileSync(file, `${JSON.stringify(what, null, 2)}\n`);
const pairs = (list) =>
  list.map((entry) => {
    const at = entry.indexOf("=");
    const [system, file] = [entry.slice(0, at), entry.slice(at + 1)];
    if (!/^(win32|darwin|linux)-(x64|arm64)$/.test(system) || !statSync(file).isFile()) throw new Error(`not <system>=<file>: ${entry}`);
    return [system, file];
  });

const main = JSON.parse(readFileSync(join(NPM, "tomada/package.json"), "utf8"));
const engines = pairs(values.engine);
if (!engines.length) throw new Error("no --engine was given");
rmSync(out, { recursive: true, force: true });

for (const [system, file] of engines) {
  const [os, cpu] = system.split("-");
  const dir = join(out, system);
  const program = os === "win32" ? "tomada-mcp.exe" : "tomada-mcp";
  mkdirSync(join(dir, "licenses"), { recursive: true });
  cpSync(file, join(dir, program));
  chmodSync(join(dir, program), 0o755);
  cpSync(join(REPO, "LICENSE"), join(dir, "LICENSE"));
  // What scripts/third_party.py wrote beside the engine.
  cpSync(join(dirname(file), "THIRD-PARTY.txt"), join(dir, "licenses", "THIRD-PARTY.txt"));
  // The fonts are inside the engine.
  for (const font of ["OFL-DMSans.txt", "OFL-NotoSans.txt"]) cpSync(join(REPO, "assets/fonts", font), join(dir, "licenses", font));
  write(join(dir, "package.json"), {
    name: `@tomada/${system}`,
    version,
    description: `Tomada's engine for ${system}. Install the package "tomada", which brings this one.`,
    license: "MIT AND OFL-1.1",
    homepage: main.homepage,
    repository: { ...main.repository, directory: "npm" },
    os: [os],
    cpu: [cpu],
    ...(os === "linux" ? { libc: ["glibc"] } : {}),
    files: [program, "licenses"],
    preferUnplugged: true,
    publishConfig: main.publishConfig,
  });
}

const dir = join(out, "tomada");
cpSync(join(NPM, "tomada"), dir, { recursive: true });
cpSync(join(REPO, "LICENSE"), join(dir, "LICENSE"));
write(join(dir, "package.json"), { ...main, version, optionalDependencies: Object.fromEntries(engines.map(([system]) => [`@tomada/${system}`, version])) });
const from = values["app-from"] ?? `https://github.com/Timmyy3000/tomada/releases/download/v${appVersion}`;
const named = (file) => {
  const name = basename(file);
  if (!name.startsWith(`Tomada_${appVersion}_`)) throw new Error(`${name} isn't the app of version ${appVersion}`);
  return name;
};
const byHand = pairs(values["by-hand"]).map(([system, file]) => (named(file), system));
const files = pairs(values.app).map(([system, file]) => {
  const name = named(file);
  const bytes = readFileSync(file);
  return [system, { name, url: `${from}/${name}`, sha256: createHash("sha256").update(bytes).digest("hex"), bytes: bytes.length }];
});
write(join(dir, "release.json"), { version: appVersion, files: Object.fromEntries(files), byHand });
console.log(`tomada ${version} for ${engines.map(([s]) => s).join(", ")}; the app ${appVersion} for ${files.map(([s]) => s).join(", ") || "no system"}${byHand.length ? `, by hand for ${byHand.join(", ")}` : ""}: ${out}`);
