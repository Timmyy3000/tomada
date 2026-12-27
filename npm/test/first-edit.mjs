#!/usr/bin/env node
/**
 * What a person's agent does first with the installed package: start the server, import a clip, cut it, put words on
 * it, look at a frame.
 *
 *   node npm/test/first-edit.mjs --work <new folder> [--without-ffmpeg "<command that downloads it>"] -- npx -y tomada@0.4.0
 *
 *   node npm/test/first-edit.mjs --work <new folder> --entry <a .claude.json>
 *
 * With --entry the server is the one that `tomada setup` put there, started as an agent does, and with a PATH that has no
 * FFmpeg. With --without-ffmpeg the server is started where there is none: the import must say what to do, and work after the
 * command has run, without a restart.
 */
import { execFileSync, execSync, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
import { delimiter, dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { inflateSync } from "node:zlib";
import { find, folder } from "../tomada/lib/ffmpeg.js";

const split = process.argv.indexOf("--") + 1 || process.argv.length;
let [command, ...args] = process.argv.slice(split);
const flag = (name) => (process.argv.indexOf(name) > 0 && process.argv.indexOf(name) < split ? process.argv[process.argv.indexOf(name) + 1] : null);
const work = resolve(flag("--work"));
mkdirSync(work, { recursive: true });
copyFileSync(join(dirname(fileURLToPath(import.meta.url)), "../../fixtures/fonts/Inter-Bold.otf"), join(work, "font.otf"));

const check = (what, ok, detail = "") => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `: ${JSON.stringify(detail)}`}`);
  if (!ok) process.exit(1);
};
const began = Date.now();
const entry = flag("--entry") && JSON.parse(readFileSync(flag("--entry"), "utf8")).mcpServers.tomada;
const env = { ...process.env, ...entry?.env };
if (entry) {
  ({ command, args } = entry);
  const PATH = Object.keys(env).find((k) => k.toUpperCase() === "PATH");
  env[PATH] = env[PATH].split(delimiter).filter((dir) => !["ffmpeg", "ffmpeg.exe"].some((name) => existsSync(join(dir, name)))).join(delimiter);
}
const server = spawn(command, args, { cwd: work, env, stdio: ["pipe", "pipe", "inherit"], shell: !entry && process.platform === "win32" });
const waiting = new Map();
createInterface({ input: server.stdout }).on("line", (line) => {
  let said;
  try {
    said = JSON.parse(line);
  } catch {
    check("only MCP on the server's output", false, line);
  }
  waiting.get(said.id)?.(said);
});
let closing = false;
const ended = new Promise((r) => server.on("exit", (code) => (check("the server runs until it is asked to end", closing, code), r(code))));
let id = 0;
const ask = (method, params) =>
  new Promise((done, failed) => {
    const mine = ++id;
    const timer = setTimeout(() => failed(new Error(`${method} took over two minutes`)), 120000);
    waiting.set(mine, (said) => (clearTimeout(timer), said.error ? failed(new Error(JSON.stringify(said.error))) : done(said.result)));
    server.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id: mine, method, params })}\n`);
  });
const attempt = (name, a) => ask("tools/call", { name, arguments: a });
const call = async (name, a) => {
  const said = await attempt(name, a);
  check(name, !said.isError, said.structuredContent);
  return said.structuredContent;
};

const { serverInfo } = await ask("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "first-edit", version: "0" } });
server.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" })}\n`);
console.log(`server ${serverInfo.name} ${serverInfo.version}, contract ${serverInfo.contract}, after ${Date.now() - began} ms`);
const project = "first.toma";
await call("project_create", { project, width: 640, height: 360, frame_rate: 30 });

const download = flag("--without-ffmpeg");
if (download) {
  check("there is no FFmpeg here that would do", !(await find()).use);
  copyFileSync(join(work, "font.otf"), join(work, "clip.mp4"));
  const said = await attempt("media_import", { project, path: "clip.mp4" });
  check("the import says how to get FFmpeg", said.isError && JSON.stringify(said.structuredContent).includes("npx tomada ffmpeg"), said.structuredContent);
  execSync(download, { stdio: "inherit", cwd: work });
  // What it is and where its source is lies beside it.
  const beside = readFileSync(join(folder(), "README.txt"), "utf8");
  check("its notice says what this build is", beside.includes("GNU General Public License, version 3") && beside.includes("FFmpeg's source: https://github.com/FFmpeg/FFmpeg/tree/"), beside);
}
const { use, from } = entry ? { use: { ffmpeg: env.TOMADA_FFMPEG, ffprobe: env.TOMADA_FFPROBE }, from: "the entry" } : await find();
check("there is an FFmpeg now", !!use);
console.log(`     from ${from}`);
execFileSync(use.ffmpeg, ["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30:duration=4", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=4", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", join(work, "clip.mp4")]);

const media = (await call("media_import", { project, path: "clip.mp4" })).hash;
const font = (await call("asset_import", { project, path: "font.otf", kind: "font" })).hash;
const edit = await call("edit_apply", {
  project,
  expected_revision: 0,
  ops: [
    { op: "add_clip", id: "shot", media, stream: "video", start: 0, source_in: 1, duration: 2 },
    { op: "add_clip", id: "sound", media, stream: "audio", start: 0, source_in: 1, duration: 2 },
    { op: "add_text", id: "title", text: "First edit", font, size_px: 72, x: 320, y: 200, align: "center", start: 0, duration: 2 },
  ],
});
check("the edit is revision 1", edit.revision === 1, edit);
const drawn = await call("render_png", { project, output: "frame.png", frame: 30 });
console.log(`     drawn on ${drawn.adapter?.name}`);
await call("render_range", { project, output: "film.mp4" });

/** The colours of an 8-bit RGB(A) PNG as the engine writes it. */
function colours(file) {
  const png = readFileSync(file);
  let [at, data, head] = [8, [], null];
  while (at < png.length) {
    const [length, kind] = [png.readUInt32BE(at), png.toString("latin1", at + 4, at + 8)];
    const body = png.subarray(at + 8, at + 8 + length);
    if (kind === "IHDR") head = { width: body.readUInt32BE(0), height: body.readUInt32BE(4) };
    if (kind === "IDAT") data.push(body);
    at += 12 + length;
  }
  return { ...head, different: new Set(inflateSync(Buffer.concat(data))).size };
}
const picture = colours(join(work, "frame.png"));
check("the frame is 640 x 360 and not empty", picture.width === 640 && picture.height === 360 && picture.different > 50, picture);
const probe = JSON.parse(execFileSync(use.ffprobe, ["-v", "error", "-show_entries", "stream=codec_name,nb_frames", "-of", "json", join(work, "film.mp4")], { encoding: "utf8" }));
check("the film has 60 frames of H.264 and sound", probe.streams.some((s) => s.codec_name === "h264" && s.nb_frames === "60") && probe.streams.some((s) => s.codec_name === "aac"), probe);
const undone = await call("edit_undo", { project, expected_revision: 1 });
check("undo takes it back", undone.revision === 2, undone);
closing = true;
server.stdin.end();
check("the server ends when its input closes", (await ended) === 0);
