import { spawn } from "node:child_process";
import { constants } from "node:os";
import { find, folder } from "./ffmpeg.js";
import { engine, exe } from "./system.js";
import { isAbsolute, join } from "node:path";

/** The engine as an MCP server: stdin and stdout are its own from here on, so nothing else may be written there. */
export async function serve(args) {
  const program = engine();
  const { use, why } = await find();
  const env = { ...process.env };
  // An empty or relative entry is the project's folder, where Linux would look for the engine's own libraries.
  if (env.LD_LIBRARY_PATH !== undefined) {
    const kept = env.LD_LIBRARY_PATH.split(/[:;]/).filter(isAbsolute).join(":");
    if (kept) env.LD_LIBRARY_PATH = kept;
    else delete env.LD_LIBRARY_PATH;
  }
  if (use) {
    env.TOMADA_FFMPEG = use.ffmpeg;
    env.TOMADA_FFPROBE = use.ffprobe;
  } else {
    // Nobody can be asked here. The engine looks where a download would go, so one made meanwhile is found at once.
    env.TOMADA_FFMPEG = join(folder(), exe("ffmpeg"));
    env.TOMADA_FFPROBE = join(folder(), exe("ffprobe"));
    env.TOMADA_FFMPEG_HELP = "Tomada needs FFmpeg and found none it can use. Ask the person to run `npx tomada ffmpeg` in a terminal of their own, outside this project's folder: it offers a checked build, and this server finds it without a restart. Don't run it here, because npx takes settings and programs from the project's folder";
    console.error(`[tomada] no FFmpeg that will do (${why}). Media can't be read until the person runs this, outside the project's folder: npx tomada ffmpeg`);
  }
  if (process.stdin.isTTY) console.error("[tomada] This is the MCP server, for an agent to talk to. To connect one, run this in a folder of your own: npx tomada setup. Ctrl+C ends it.");
  const child = spawn(program, args, { stdio: "inherit", env, windowsHide: true });
  // The client closes the engine's input to end it. A signal to this process has to reach the engine too.
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, () => child.kill(signal));
  return new Promise((done, failed) => {
    child.on("error", (e) => failed(new Error(`the engine didn't start: ${e.message}`)));
    child.on("exit", (code, signal) => done(code ?? 128 + (constants.signals[signal] ?? 0)));
  });
}
