import { execFile } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { promisify } from "node:util";
import { words } from "./main.js";
import { ask, byHand, download, exe, home, megabytes, onPath, remove, SYSTEM } from "./system.js";
import { untar } from "./tar.js";
import { unzip } from "./zip.js";

/** What a render is made with. */
const NEEDS = ["libx264", "ffv1", "aac"];

/**
 * The FFmpeg to download where the system has none that will do: the build the Windows installer carries, and the same
 * version for the others. Each address holds this one version, and nothing is unpacked before its hash fits. All are
 * under the GPL 3. (Martin Riedl's for Linux is not: it has parts that are not free, and nobody may pass it on.)
 */
const RIEDL = "https://ffmpeg.martin-riedl.de/download";
const BTBN = "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/autobuild-2026-10-31-12-59";
const LINUX = "ffmpeg-n9.0.2-39-g7adfbe40dc-linux64-gpl-shared-9.0";

/**
 * What is taken of the build for Linux, and where it goes in Tomada's folder. The two programs look for their libraries
 * in `../lib`, by the name with the first number. In the archive that is a link; here the library itself is called so.
 */
function linux() {
  const libraries = { avcodec: "63.1.102", avdevice: "63.1.102", avfilter: "12.1.102", avformat: "63.1.102", avutil: "61.1.102", swresample: "7.1.102", swscale: "10.1.102" };
  const takes = { "LICENSE.txt": "LICENSE.txt", "bin/ffmpeg": "bin/ffmpeg", "bin/ffprobe": "bin/ffprobe" };
  for (const [name, version] of Object.entries(libraries)) takes[`lib/lib${name}.so.${version}`] = `lib/lib${name}.so.${version.split(".")[0]}`;
  return Object.fromEntries(Object.entries(takes).map(([inside, to]) => [`${LINUX}/${inside}`, to]));
}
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
  // The last build of a month stays there for two years: this one until October 2028.
  "linux-x64": {
    by: "BtbN",
    files: [{ url: `${BTBN}/${LINUX}.tar.xz`, sha256: "90a42a7d9689c031beacc3d03b139fd8243351d616988e8a74188df949fe5d08", bytes: 68594880, unpacked: 244080640, takes: linux() }],
  },
};

/** Who built each, and where the source of what is inside is named. */
const BUILT = {
  "win32-x64": "Built by gyan.dev: https://www.gyan.dev/ffmpeg/builds/",
  "darwin-arm64": `Built by Martin Riedl (https://ffmpeg.martin-riedl.de), whose build script names the source of every library inside:
https://git.martin-riedl.de/ffmpeg/build-script/src/commit/6a611e19870e197bc37c6e4c7fccddebd3715466`,
  "linux-x64": `Built by BtbN, with the 39 fixes that came to FFmpeg's branch 9.0 after 9.0.2: ${BTBN}/${LINUX}.tar.xz
The scripts that built it name the source of every library inside:
https://github.com/FFmpeg-Builds/FFmpeg-Builds/tree/autobuild-2026-10-31-12-59`,
};
const SOURCE = { "linux-x64": "7adfbe40dcde598f93a6963d2f7b22cd75202ccc" };

/** What lies beside the programs, for each system. */
export const notice = (system) => `These are ffmpeg and ffprobe 9.0.2, unmodified, by the FFmpeg project (https://ffmpeg.org).
Tomada starts them as programs of their own and is no part of them.
They are under the GNU General Public License, version 3: https://www.gnu.org/licenses/gpl-3.0.html

${BUILT[system]}

FFmpeg's source: https://github.com/FFmpeg/FFmpeg/tree/${SOURCE[system] ?? "946fcce07b6dcd0331c8cc609192aeff5e1924f8"}
`;

const run = promisify(execFile);
const PRINTED = " (setup --print, where the entry was printed for another MCP client)";
const LINUX_HERE = SYSTEM === "linux-x64";
export const folder = () => join(home(), LINUX_HERE ? "ffmpeg-9.0.2-btbn" : "ffmpeg-9.0.2");
export const pair = (dir) => ({ ffmpeg: join(dir, exe("ffmpeg")), ffprobe: join(dir, exe("ffprobe")) });
/** The programs of a download, there or not yet. */
export const downloaded = () => pair(LINUX_HERE ? join(folder(), "bin") : folder());
/** The build that 0.9.4 and older downloaded for Linux. Who has it goes on using it. */
const before = () => (LINUX_HERE ? [pair(join(home(), "ffmpeg-9.0.2"))] : []);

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
  const ours = [downloaded(), ...before()].find((p) => existsSync(p.ffmpeg) && existsSync(p.ffprobe));
  if (ours) return { use: ours, from: dirname(ours.ffmpeg) };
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
      const packed = join(work, `${i}.packed`);
      await download(file.url, packed, file);
      if (file.takes) await untar(packed, Object.fromEntries(Object.entries(file.takes).map(([inside, to]) => [inside, join(dir, to)])), file.unpacked);
      else unzip(packed, Object.fromEntries(file.holds.map((name) => [name, join(dir, name.split("/").pop())])));
    }
    writeFileSync(join(dir, "README.txt"), notice(SYSTEM));
    const why = await lacks(pair(LINUX_HERE ? join(dir, "bin") : dir));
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
  if (build.files.some((f) => f.takes) && !onPath("xz")) {
    console.log(`Tomada can download one, and needs the program xz to unpack it, which isn't here either. Install FFmpeg from your system's packages, or xz (the package xz-utils or xz). Then ${byHand("setup")}${PRINTED}`);
    return false;
  }
  console.log(`  Download   FFmpeg 9.0.2 by ${build.by}, ${megabytes(build.files.reduce((sum, f) => sum + f.bytes, 0))}, checked against its hash
  From       ${build.files.map((f) => f.url).join("\n             ")}
  Goes to    ${folder()}
  License    GNU GPL 3; it is a program of its own beside Tomada`);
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
