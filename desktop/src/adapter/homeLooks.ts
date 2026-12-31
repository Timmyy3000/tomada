import type { Frames } from "../domain/types";
import { ENGINE_CONTRACT } from "./engine/engineClient";
import { EngineError, McpClient } from "./engine/mcp";
import { parseTime, toNumber } from "./engine/time";
import type { LineTransport } from "./engine/transport";
import { LOOK_ON_S, laterFrame } from "./keptPictures";

/*
 * A look at a project for its card on Home, without opening it: what it is called, how long it is and one small picture.
 * In an engine of its own, so the app's own never waits, and one project at a time. The engine reads with the rules it
 * always has (no effect nobody allowed, no file outside the folder), refuses without a question to the person, and is
 * started so that it can't write to a project (`spawn`).
 */

/** What a look found. No `picture`: none of the frames tried has anything to see, or can be drawn here. */
export interface Look {
  name?: string;
  duration: Frames;
  fps: number;
  empty: boolean;
  frame: Frames;
  picture: Blob | null;
}
/** Why there is nothing to tell: a newer Tomada saved it, or it can't be read. */
export type Unread = "newer" | "unreadable";

/** Home is there and still before the first look starts its engine (ms). */
const SETTLE_MS = 700;
/** The engine stays this long for the next card scrolled to (ms). */
const LINGER_MS = 5000;
/** A project that takes longer for one answer gets no picture this way (ms): its engine is stopped. */
const MOST_MS = 20_000;

interface Start {
  name?: string | null;
  counts: { layers: number; cues?: number };
  timeline?: { frame_rate: string | number; clip_count: number; frames?: number } | null;
}

export class HomeLooks {
  private engine: { root: string; mcp: Promise<McpClient> } | null = null;
  private queue: Promise<unknown> = Promise.resolve();
  private run = new AbortController();
  private idle: ReturnType<typeof setTimeout> | undefined;

  /** `small`: a picture made small for Home, or null when there is nothing to see in it. */
  constructor(
    private readonly spawn: (root: string) => Promise<LineTransport>,
    private readonly small: (picture: Blob) => Promise<Blob | null>,
  ) {}

  /** Look at `project`, from `root`; `frame` is tried first. Null when it was stopped, or `signal` ended before its turn. */
  look(root: string, project: string, frame: Frames | undefined, signal: AbortSignal): Promise<Look | Unread | null> {
    const run = this.run.signal;
    const turn = this.queue.then(async () => {
      if (!this.engine) await rest(SETTLE_MS, run);
      if (run.aborted || signal.aborted) return null;
      clearTimeout(this.idle);
      try {
        return await this.see(root, project, frame, run);
      } catch (e) {
        if (run.aborted) return null;
        throw e;
      } finally {
        if (!run.aborted) this.idle = setTimeout(() => this.letGo(), LINGER_MS);
      }
    });
    this.queue = turn.catch(() => {});
    return turn;
  }

  /** At once, whatever it is at: a project is being opened, and that is what the computer is for now. */
  stop(): void {
    this.run.abort();
    this.run = new AbortController();
    this.letGo();
  }

  private letGo(): void {
    clearTimeout(this.idle);
    const engine = this.engine;
    this.engine = null;
    engine?.mcp.then((m) => m.close(), () => {});
  }

  private async see(root: string, project: string, wanted: Frames | undefined, run: AbortSignal): Promise<Look | Unread> {
    let start: Start;
    const mcp = await this.within(this.at(root), run);
    try {
      start = await this.within(mcp.callTool<Start>("project_status", { project, detail: "start" }), run);
    } catch (e) {
      if (e instanceof EngineError && e.code === "newer_format") return "newer";
      if (e instanceof EngineError && ["corrupt", "not_found", "unsafe_path"].includes(e.code)) return "unreadable";
      throw e;
    }
    const { timeline, counts } = start;
    const fps = timeline ? toNumber(parseTime(timeline.frame_rate)) : 0;
    const duration = timeline?.frames ?? 0;
    const about = { ...(start.name ? { name: start.name } : {}), duration, fps };
    if (!timeline?.clip_count && !counts.layers && !counts.cues) return { ...about, empty: true, frame: 0, picture: null };
    // Where it stood when it was last open, or a little way in: films begin with black, and with titles not there yet.
    const first = wanted !== undefined && wanted < duration ? wanted : Math.floor(Math.min(fps, duration * 0.1));
    // One without a timeline is a still.
    const frames = duration ? [first, ...LOOK_ON_S.flatMap((s) => laterFrame(first, s, fps, duration) ?? [])] : [undefined];
    for (const frame of frames) {
      const drawn = await this.within(mcp.picture("render_png", { project, ...(frame === undefined ? {} : { frame }) }), run).catch((e: unknown) => {
        // This one can't be drawn here (a file that is gone, an effect nobody allowed): another may not need it.
        if (e instanceof EngineError && !["timeout", "engine_exited"].includes(e.code) && !run.aborted) return null;
        throw e;
      });
      const picture = drawn && (await this.small(drawn));
      if (picture) return { ...about, empty: false, frame: frame ?? 0, picture };
    }
    return { ...about, empty: false, frame: 0, picture: null };
  }

  private at(root: string): Promise<McpClient> {
    if (this.engine?.root === root) return this.engine.mcp;
    this.letGo();
    const engine = { root, mcp: this.start(root) };
    this.engine = engine;
    const gone = () => void (this.engine === engine && (this.engine = null));
    engine.mcp.then((m) => m.exitedPromise.then(gone), gone);
    return engine.mcp;
  }

  private async start(root: string): Promise<McpClient> {
    const mcp = new McpClient(await this.spawn(root), { clientName: "tomada-desktop-home" });
    const info = await mcp.initialize();
    if (info.contract === ENGINE_CONTRACT) return mcp;
    mcp.close();
    throw new EngineError("unsupported", `Home’s engine reports contract ${info.contract ?? "none"}, not ${ENGINE_CONTRACT}.`);
  }

  /** `answer`, unless the run is stopped or it takes too long: then the engine goes too, as it may be at it still. */
  private within<T>(answer: Promise<T>, run: AbortSignal): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const end = (code: string) => {
        if (code === "timeout") this.letGo();
        reject(new EngineError(code, "The look at a project for Home was stopped."));
      };
      const stopped = () => end("cancelled");
      if (run.aborted) return stopped();
      const timer = setTimeout(() => end("timeout"), MOST_MS);
      run.addEventListener("abort", stopped, { once: true });
      void answer.then(resolve, reject).finally(() => {
        clearTimeout(timer);
        run.removeEventListener("abort", stopped);
      });
    });
  }
}

const rest = (ms: number, until: AbortSignal) =>
  new Promise<void>((done) => {
    if (until.aborted) return done();
    const timer = setTimeout(done, ms);
    until.addEventListener("abort", () => (clearTimeout(timer), done()), { once: true });
  });
