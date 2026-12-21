import { Channel, invoke } from "@tauri-apps/api/core";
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

export class EngineSpawnError extends Error {
  override readonly name = "EngineSpawnError";
}

/**
 * Start `tomada-mcp --root <root> --no-app`, the bundled engine. The native side starts it (src-tauri/src/sidecar.rs)
 * after checking the folder; `--no-app`: the app's own engine stays on its workspace and never follows session
 * records (its own or another app's). It keeps the app's environment as the app was started, so `PATH`,
 * `TOMADA_FFMPEG`, `TOMADA_FFPROBE` and `TOMADA_ADAPTER` reach it; the webview can't change any of it.
 */
export function spawnEngine(root: string): Promise<LineTransport> {
  return spawnNative("engine", stripVerbatimPrefix(root), "the Tomada engine", "Build it and run scripts/link-engine.ps1 or scripts/link-engine.sh, then restart the app.");
}

/** What the native side streams from a sidecar it started (src-tauri/src/sidecar.rs). */
type SidecarEvent = { type: "line"; line: string } | { type: "exit"; code: number | null; stderr: string };

/**
 * Start the agent host (agent-host/, built by `bun run build:agent`) for the open project. The native side starts it,
 * not the webview: it checks the project's folder and gives it a fixed environment, so nothing here can choose its
 * folder, arguments or environment.
 */
export function spawnAgentHost(project: string): Promise<LineTransport> {
  return spawnNative("agent", project, "the agent host", "Build it with bun run build:agent, then restart the app.");
}

/** A sidecar the native side starts for `kind` on `path` (see sidecar_start), as a line transport. */
async function spawnNative(kind: string, path: string, what: string, fix: string): Promise<LineTransport> {
  const lineListeners = new Set<(line: string) => void>();
  const exitListeners = new Set<(code: number | null, stderrTail: string) => void>();
  const queued: string[] = [];
  let exited: { code: number | null; stderr: string } | null = null;
  const onEvent = new Channel<SidecarEvent>();
  onEvent.onmessage = (e) => {
    if (e.type === "line") {
      if (lineListeners.size === 0) queued.push(e.line);
      else for (const cb of lineListeners) cb(e.line);
      return;
    }
    exited = { code: e.code, stderr: e.stderr };
    for (const cb of exitListeners) cb(e.code, e.stderr);
    exitListeners.clear();
  };
  let id: number;
  try {
    id = await invoke<number>("sidecar_start", { kind, path, onEvent });
  } catch (err) {
    throw new EngineSpawnError(`Couldn't start ${what}. ${fix} Details: ${String(err)}`);
  }
  let closing: Promise<void> | null = null;
  return {
    async send(line) {
      if (line.includes("\n")) throw new Error("A transport line can't contain a newline.");
      if (exited) throw new Error(`${what[0]!.toUpperCase()}${what.slice(1)} has stopped.`);
      await invoke("sidecar_write", { id, line });
    },
    onLine(cb) {
      lineListeners.add(cb);
      if (queued.length) for (const line of queued.splice(0)) cb(line);
      return () => lineListeners.delete(cb);
    },
    onExit(cb) {
      if (exited) {
        const { code, stderr } = exited;
        queueMicrotask(() => cb(code, stderr));
        return () => {};
      }
      exitListeners.add(cb);
      return () => exitListeners.delete(cb);
    },
    close() {
      closing ??= exited ? Promise.resolve() : invoke<void>("sidecar_kill", { id }).catch(() => {});
      return closing;
    },
  };
}
