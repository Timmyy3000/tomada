import { execFile } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { promisify } from "node:util";
import { words } from "./main.js";
import { ask, byHand, download, exe, home, megabytes, onPath, remove, SYSTEM } from "./system.js";
import { unzip } from "./zip.js";

/** What a render is made with. */
const NEEDS = ["libx264", "ffv1", "aac"];

/**
 * The FFmpeg to download where the system has none that will do: the build the Windows installer carries, and the same
 * version for the others. Each address holds this one version, and nothing is unpacked before its hash fits. Those for
 * Windows and Mac are under the GPL 3. The one for Linux also has parts that are not free (`--enable-nonfree`, for
 * DeckLink cards) and says of itself that it is "not legally redistributable": the person's computer gets it from its
 * maker, and Tomada must never carry it or pass it on.
 */
const RIEDL = "https://ffmpeg.martin-riedl.de/download";
export const BUILDS = {
  "win32-x64": {
    by: "gyan.dev",
    files: [{ url: "https://github.com/GyanD/codexffmpeg/releases/download/9.0.2/ffmpeg-9.0.2-essentials_build.zip", sha256: "60f467265b1e312373dbcd92200c2618a74850f98d3d078e94296bb3fa2047ba", bytes: 114768076, holds: ["bin/ffmpeg.exe", "bin/ffprobe.exe"] }],
  },
  "darwin-arm64": {
    by: "Martin Riedl",
    files: [
      { url: `${RIEDL}/macos/arm64/1789931890_9.0.2/ffmpeg.zip`, sha256: "c8ed4c4e6978a03c485edbfe4e0a5dc2380f8a30bba5150531b31b094492d924", bytes: 28395699, holds: ["ffmpeg"] },
      { url: `${RIEDL}/macos/arm64/1789931890_9.0.2/ffprobe.zip`, sha256: "fcbe839537485eaee7a7a8bc5cbc0f90d53617e80943e8a5b2e31cb851197ea6", bytes: 28317701, holds: ["ffprobe"] },
    ],
  },
  "linux-x64": {
    by: "Martin Riedl",
    nonfree: true,
    files: [
      { url: `${RIEDL}/linux/amd64/1789931100_9.0.2/ffmpeg.zip`, sha256: "fa8ecf4abbd290d98f7d188b8649cc6b391ae209a98452be955a15aab1909d7f", bytes: 33326445, holds: ["ffmpeg"] },
      { url: `${RIEDL}/linux/amd64/1789931100_9.0.2/ffprobe.zip`, sha256: "3f428c49070be3d24ec338602b76d412e401ffcb8a5641ef0e729181a232fc32", bytes: 33223234, holds: ["ffprobe"] },
    ],
  },
};

const GPL = `They are under the GNU General Public License, version 3:
https://www.gnu.org/licenses/gpl-3.0.html`;
const NONFREE = `They are made of parts under the GNU General Public License, version 3
(https://www.gnu.org/licenses/gpl-3.0.html), and of parts that are not free, for DeckLink cards. FFmpeg says of such
a build: "This version of ffmpeg has nonfree parts compiled in. Therefore it is not legally redistributable." Your
computer downloaded it from its maker. Use it here, and don't pass it on to others.`;

/** What lies beside the programs, for each system. */
export const notice = (system) => `These are ffmpeg and ffprobe 9.0.2, unmodified, by the FFmpeg project (https://ffmpeg.org).
Tomada starts them as programs of their own and is no part of them.
${BUILDS[system].nonfree ? NONFREE : GPL}

Built by gyan.dev (Windows, https://www.gyan.dev/ffmpeg/builds/) or Martin Riedl (Mac and Linux,
https://ffmpeg.martin-riedl.de), whose build script names the source of every library inside:
https://git.martin-riedl.de/ffmpeg/build-script/src/commit/6a611e19870e197bc37c6e4c7fccddebd3715466

FFmpeg's source: https://github.com/FFmpeg/FFmpeg/tree/946fcce07b6dcd0331c8cc609192aeff5e1924f8
`;

const run = promisify(execFile);
const PRINTED = " (setup --print, where the entry was printed for another MCP client)";
export const folder = () => join(home(), "ffmpeg-9.0.2");
export const pair = (dir) => ({ ffmpeg: join(dir, exe("ffmpeg")), ffprobe: join(dir, exe("ffprobe")) });

/** Whether these two programs run and can do what Tomada needs. What they lack, or null. */
export async function lacks({ ffmpeg, ffprobe }) {
  if (!ffmpeg || !ffprobe) return "it isn't installed";
  // In its own folder: it can look for parts of itself in the one it is started in, which is the project's here.
  const options = { cwd: dirname(ffmpeg), timeout: 15000, windowsHide: true, maxBuffer: 8 << 20 };
  try {
    const [{ stdout }] = await Promise.all([run(ffmpeg, ["-hide_banner", "-encoders"], options), run(ffprobe, ["-version"], options)]);
    const has = new Set(stdout.split("\n").map((line) => line.trim().split(/\s+/)[1]));
    const missing = NEEDS.filter((n) => !has.has(n));
    return missing.length ? `it has no ${missing.join(", ")}` : null;
  } catch (e) {
    return e.code === "ENOENT" ? "it isn't installed" : `it doesn't run (${e.code ?? e.message})`;
  }
}

/** The FFmpeg to use: what the person named, the system's, or the one downloaded before. `use` is null when none will do. */
export async function find() {
  const env = process.env;
  // Whole paths, also for the engine: see onPath. Only a bare name is looked for there.
  const whole = (named, name) => (named && /[\\/]/.test(named) ? resolve(named) : onPath((named || name).replace(/\.exe$/i, "")));
  const own = { ffmpeg: whole(env.TOMADA_FFMPEG, "ffmpeg"), ffprobe: whole(env.TOMADA_FFPROBE, "ffprobe") };
  const why = await lacks(own);
  if (!why) return { use: own, from: env.TOMADA_FFMPEG ? "TOMADA_FFMPEG" : "the system" };
  const ours = pair(folder());
  if (existsSync(ours.ffmpeg) && existsSync(ours.ffprobe)) return { use: ours, from: folder() };
  return { use: null, why };
}

/** Download the pinned build into its folder, whole or not at all. */
async function fetchBuild(build) {
  mkdirSync(home(), { recursive: true });
  const work = mkdtempSync(join(home(), "download-"));
  try {
    const dir = join(work, "ffmpeg");
    mkdirSync(dir);
    for (const [i, file] of build.files.entries()) {
      const zip = join(work, `${i}.zip`);
      await download(file.url, zip, file);
      unzip(zip, Object.fromEntries(file.holds.map((name) => [name, join(dir, name.split("/").pop())])));
    }
    writeFileSync(join(dir, "README.txt"), notice(SYSTEM));
    const why = await lacks(pair(dir));
    if (why) throw new Error(`the downloaded FFmpeg can't be used here: ${why}`);
    remove(folder());
    renameSync(dir, folder());
  } finally {
    remove(work);
  }
}

/** Have an FFmpeg: the one there is, or a download the person agreed to. Whether there is one now. */
export async function ensure({ yes = false } = {}) {
  const found = await find();
  if (found.use) {
    console.log(`FFmpeg: ${found.from === "the system" ? "the system's will do" : `using ${found.from}`}.`);
    return true;
  }
  console.log(`FFmpeg: Tomada reads and writes media with it, and the system's won't do: ${found.why}.`);
  const build = BUILDS[SYSTEM];
  if (!build) {
    console.log(`There is no download for this system. Install FFmpeg with libx264, or name one with TOMADA_FFMPEG and TOMADA_FFPROBE. Then ${byHand("setup")}${PRINTED}`);
    return false;
  }
  console.log(`  Download   FFmpeg 9.0.2 by ${build.by}, ${megabytes(build.files.reduce((sum, f) => sum + f.bytes, 0))}, checked against its hash
  From       ${build.files.map((f) => f.url).join("\n             ")}
  Goes to    ${folder()}
  License    ${build.nonfree ? "GNU GPL 3, with parts that are not free: for you to use, not to pass on. You get it from its maker, not from\n             Tomada, and it is a program of its own" : "GNU GPL 3; it is a program of its own beside Tomada"}`);
  if (!(await ask("Download it?", yes))) return false;
  await fetchBuild(build);
  console.log("FFmpeg is there, and it runs.");
  return true;
}

export async function command(args) {
  const { yes } = words(args, { flags: ["yes"] });
  if (!(await ensure({ yes }))) return 1;
  console.log(`An agent that was connected before may still look for another one. If it can't read media, ${byHand("setup")}${PRINTED}`);
  return 0;
}
