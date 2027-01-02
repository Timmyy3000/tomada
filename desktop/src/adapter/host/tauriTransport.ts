import { Channel, invoke } from "@tauri-apps/api/core";
import type { LiveTransport } from "../../live/engine";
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
 * `forAgent`: for an agent's calls. That one reads nothing the person is bringing in from elsewhere.
 */
export function spawnEngine(root: string, forAgent = false): Promise<LineTransport> {
  return spawnNative(forAgent ? "agent-engine" : "engine", stripVerbatimPrefix(root), "the Tomada engine", "Build it and run scripts/link-engine.ps1 or scripts/link-engine.sh, then restart the app.");
}

/** An engine for Home, which looks at projects nobody opened: `--read-only`, so no project file changes by it. */
export function spawnLookEngine(root: string): Promise<LineTransport> {
  return spawnNative("look", stripVerbatimPrefix(root), "a look at the projects", "It needs an engine that knows --read-only.");
}

/** WebView2's own channel, by which the native side hands this page shared memory. */
interface WebView2 {
  addEventListener(type: "sharedbufferreceived", cb: (e: SharedBufferEvent) => void): void;
  removeEventListener(type: "sharedbufferreceived", cb: (e: SharedBufferEvent) => void): void;
  releaseBuffer(memory: ArrayBuffer): void;
}
interface SharedBufferEvent {
  additionalData?: { live?: number };
  getBuffer(): ArrayBuffer;
}
/** The memory is posted before the native side answers; its event may still come after (ms). */
const BUFFER_WAIT_MS = 2000;

/** Start `tomada-mcp --live` on the workspace: the engine that draws the live preview (src-tauri/src/live.rs). */
export async function spawnLiveEngine(root: string): Promise<LiveTransport> {
  const engine = await spawnNative("live", stripVerbatimPrefix(root), "the live preview", "It needs an engine that knows --live.");
  /** The `open` line each memory came with. */
  const lines = new WeakMap<ArrayBuffer, number>();
  return {
    ...engine,
    release(memory) {
      (window as { chrome?: { webview?: Partial<WebView2> } }).chrome?.webview?.releaseBuffer?.(memory);
      void invoke("live_release", { id: engine.id, request: lines.get(memory) ?? -1 }).catch(() => {});
    },
    async open(id, line, bytes, folder = root) {
      const page = (window as { chrome?: { webview?: Partial<WebView2> } }).chrome?.webview;
      const listens = !!page?.addEventListener;
      let got: (memory: ArrayBuffer | null) => void = () => {};
      const memory = new Promise<ArrayBuffer | null>((r) => (got = r));
      const hear = (e: SharedBufferEvent) => {
        if (e.additionalData?.live === id) got(e.getBuffer());
      };
      if (listens) page.addEventListener!("sharedbufferreceived", hear);
      try {
        const shared = await invoke<boolean>("live_open", { id: engine.id, folder: stripVerbatimPrefix(folder), line, bytes: listens ? bytes : 0 });
        if (!shared) return null;
        const timer = setTimeout(() => got(null), BUFFER_WAIT_MS);
        const mine = await memory.finally(() => clearTimeout(timer));
        // The engine has it and the page never got it: once more, over a local connection.
        if (mine) lines.set(mine, id);
        else await invoke("live_open", { id: engine.id, folder: stripVerbatimPrefix(folder), line, bytes: 0 });
        return mine;
      } finally {
        if (listens) page.removeEventListener?.("sharedbufferreceived", hear);
      }
    },
  };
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
async function spawnNative(kind: string, path: string, what: string, fix: string): Promise<LineTransport & { id: number }> {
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
    throw new EngineSpawnError(`Couldn’t start ${what}. ${fix} Details: ${String(err)}`);
  }
  let closing: Promise<void> | null = null;
  return {
    id,
    async send(line) {
      if (line.includes("\n")) throw new Error("A transport line can’t contain a newline.");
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
