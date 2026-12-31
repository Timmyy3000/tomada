import type { LineTransport } from "../transport";

/*
 * Test-only: a LineTransport over a Node child process. The app has no Node
 * type definitions, so Node modules are loaded untyped and described by the
 * few members used here.
 */

interface Readable {
  on(ev: "data", cb: (chunk: { toString(enc: string): string }) => void): void;
}
interface Child {
  stdin: { write(s: string): boolean; end(): void; on(ev: "error", cb: () => void): void };
  stdout: Readable;
  stderr: Readable;
  on(ev: "close", cb: (code: number | null) => void): void;
  kill(signal?: string): boolean;
}
interface ChildProcess {
  spawn(cmd: string, args: string[], opts: { stdio: string[]; env?: Record<string, string | undefined> }): Child;
  spawnSync(cmd: string, args: string[], opts: { encoding: string }): { status: number | null; stderr: string };
}

export const nodeModule = <T>(name: string): Promise<T> => import(/* @vite-ignore */ name) as Promise<T>;

export const env = (name: string): string | undefined =>
  (globalThis as { process?: { env: Record<string, string | undefined> } }).process?.env[name];

const STDERR_TAIL = 4096;

export interface NodeTransport extends LineTransport {
  /** Kill the process outright, as a crash would. */
  kill(): void;
  /** Resolves with the exit code once the process has ended. */
  exited: Promise<number | null>;
}

/** `person`: another one than the test's own, with a home of their own. `more`: further arguments. */
export async function spawnEngine(bin: string, root: string, person = "", more: string[] = []): Promise<NodeTransport> {
  const cp = await nodeModule<ChildProcess>("node:child_process");
  // Never the real app's folder (%APPDATA%\Tomada): a home inside the test's own root, removed with it, and no
  // app session to follow.
  const home = `${root}/.tomada-home${person}`;
  const procEnv = (globalThis as { process?: { env: Record<string, string | undefined> } }).process?.env;
  const child = cp.spawn(bin, ["--root", root, "--no-app", ...more], { stdio: ["pipe", "pipe", "pipe"], env: { ...procEnv, TOMADA_HOME: home } });
  child.stdin.on("error", () => {}); // writes after exit; reported through onExit
  let lineCb: (line: string) => void = () => {};
  let exitCb: (code: number | null, tail: string) => void = () => {};
  let buffer = "";
  let stderr = "";
  let alive = true;
  child.stdout.on("data", (chunk) => {
    buffer += chunk.toString("utf8");
    let i: number;
    while ((i = buffer.indexOf("\n")) >= 0) {
      const line = buffer.slice(0, i);
      buffer = buffer.slice(i + 1);
      lineCb(line);
    }
  });
  // Drained, never parsed: only the tail is kept for the exit report.
  child.stderr.on("data", (chunk) => {
    stderr = (stderr + chunk.toString("utf8")).slice(-STDERR_TAIL);
  });
  const exited = new Promise<number | null>((resolve) => {
    child.on("close", (code) => {
      alive = false;
      if (buffer) lineCb(buffer);
      exitCb(code, stderr);
      resolve(code);
    });
  });
  return {
    send: (line) => {
      if (alive) child.stdin.write(`${line}\n`);
    },
    onLine: (cb) => {
      lineCb = cb;
    },
    onExit: (cb) => {
      exitCb = cb;
    },
    close: () => child.stdin.end(),
    kill: () => {
      child.kill("SIGKILL");
    },
    exited,
  };
}

/** A short test clip with picture and sound, made with ffmpeg. */
export async function makeClip(path: string, seconds = 2, sound = true): Promise<void> {
  const cp = await nodeModule<ChildProcess>("node:child_process");
  const r = cp.spawnSync(
    "ffmpeg",
    [
      "-loglevel", "error", "-y",
      "-f", "lavfi", "-i", `testsrc=size=320x240:rate=30:duration=${seconds}`,
      ...(sound ? ["-f", "lavfi", "-i", `sine=frequency=440:sample_rate=48000:duration=${seconds}`] : []),
      "-c:v", "libx264", "-pix_fmt", "yuv420p", ...(sound ? ["-c:a", "aac", "-shortest"] : []), path,
    ],
    { encoding: "utf8" },
  );
  if (r.status !== 0) throw new Error(`ffmpeg failed: ${r.stderr}`);
}
