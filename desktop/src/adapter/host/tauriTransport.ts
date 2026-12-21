import { Command, type Child } from "@tauri-apps/plugin-shell";
import { LineSplitter, TailBuffer } from "./lines";
import { stripVerbatimPrefix } from "./paths";

/**
 * Line transport over the local `tomada-mcp` process (newline-delimited
 * JSON-RPC on stdio). This is the shape `src/adapter/engine/transport.ts`
 * defines; it's repeated here so the host compiles on its own, and the two are
 * structurally the same.
 */
export interface LineTransport {
  /** Write one line (no embedded newlines) to the engine's stdin. */
  send(line: string): Promise<void>;
  /** Receive each complete stdout line. Lines that arrive before the first listener are queued. */
  onLine(cb: (line: string) => void): () => void;
  /** Called once when the process ends, with its exit code and the end of its stderr. */
  onExit(cb: (code: number | null, stderrTail: string) => void): () => void;
  /** Stop the engine. Safe to call more than once. */
  close(): Promise<void>;
}

/** Must match `bundle.externalBin` in tauri.conf.json and the shell scope in capabilities/default.json. */
export const ENGINE_SIDECAR = "binaries/tomada-mcp";
export const AGENT_SIDECAR = "binaries/tomada-agent";

export class EngineSpawnError extends Error {
  override readonly name = "EngineSpawnError";
}

/** What the shell plugin hands us for a raw-encoded stream chunk. */
type RawChunk = Uint8Array | number[] | string;

function toBytes(chunk: RawChunk): Uint8Array | string {
  return Array.isArray(chunk) ? Uint8Array.from(chunk) : chunk;
}

/**
 * Start `tomada-mcp --root <root> --no-app` as the bundled sidecar. `--no-app`: the app's own engine
 * stays on its workspace and never follows session records (its own or another app's). The child inherits
 * the app's environment, so `PATH`, `TOMADA_FFMPEG`, `TOMADA_FFPROBE` and
 * `TOMADA_ADAPTER` reach the engine unchanged.
 */
export function spawnEngine(root: string): Promise<LineTransport> {
  return spawnSidecar(ENGINE_SIDECAR, ["--root", stripVerbatimPrefix(root), "--no-app"], "the Tomada engine", "Build it and run scripts/link-engine.ps1 or scripts/link-engine.sh, then restart the app.");
}

/** Start the agent host (agent-host/, built by `bun run build:agent`) on a folder: newline JSON on stdio, like the engine. */
export function spawnAgentHost(root: string): Promise<LineTransport> {
  return spawnSidecar(AGENT_SIDECAR, ["--root", stripVerbatimPrefix(root)], "the agent host", "Build it with bun run build:agent, then restart the app.");
}

async function spawnSidecar(name: string, args: string[], what: string, fix: string): Promise<LineTransport> {
  const command = Command.sidecar(name, args, {
    // Raw bytes: we do our own line splitting so a chunk boundary can't break a message.
    encoding: "raw",
    // Job object on Windows, process group elsewhere: kill also stops the engine's ffmpeg children.
    processGroup: true,
  });

  const stdout = new LineSplitter();
  const stderr = new TailBuffer();
  const lineListeners = new Set<(line: string) => void>();
  const exitListeners = new Set<(code: number | null, stderrTail: string) => void>();
  const queued: string[] = [];
  let exited: { code: number | null } | null = null;
  let child: Child | null = null;

  const emitLines = (lines: string[]) => {
    for (const line of lines) {
      if (line === "") continue;
      if (lineListeners.size === 0) queued.push(line);
      else for (const cb of lineListeners) cb(line);
    }
  };

  command.stdout.on("data", (chunk: RawChunk) => emitLines(stdout.push(toBytes(chunk))));
  command.stderr.on("data", (chunk: RawChunk) => stderr.push(toBytes(chunk)));
  command.on("error", (err: unknown) => stderr.push(`\n[host] ${String(err)}\n`));
  command.on("close", ({ code }: { code: number | null }) => {
    emitLines(stdout.flush());
    exited = { code };
    const tail = stderr.toString();
    for (const cb of exitListeners) cb(code, tail);
    exitListeners.clear();
  });

  try {
    child = await command.spawn();
  } catch (err) {
    throw new EngineSpawnError(`Couldn't start ${what} (${name}). ${fix} Details: ${String(err)}`);
  }

  let closing: Promise<void> | null = null;

  return {
    async send(line) {
      if (line.includes("\n")) throw new Error("A transport line can't contain a newline.");
      if (exited) throw new Error("The engine has stopped.");
      await child!.write(line + "\n");
    },
    onLine(cb) {
      lineListeners.add(cb);
      if (queued.length) for (const line of queued.splice(0)) cb(line);
      return () => lineListeners.delete(cb);
    },
    onExit(cb) {
      if (exited) {
        const { code } = exited;
        queueMicrotask(() => cb(code, stderr.toString()));
        return () => {};
      }
      exitListeners.add(cb);
      return () => exitListeners.delete(cb);
    },
    close() {
      // The shell plugin has no way to close a child's stdin from JS, so this
      // kills the job/process group. The engine's own clean stop is stdin EOF.
      closing ??= exited ? Promise.resolve() : child!.kill().catch(() => {});
      return closing;
    },
  };
}
