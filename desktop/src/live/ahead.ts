import type { LiveTransport } from "./engine";

type Start = () => Promise<LiveTransport>;

/** How long an engine may take to say that it has let go of a project (ms). */
const LEAVE_MS = 1000;

/**
 * The live engines of the whole app. The graphics card takes a second or more to start, so one engine goes from project
 * to project, in whichever folder: started before it is asked for, and kept when its project is left. There is never
 * more than one waiting, and none beside one in use.
 */
export class LiveEngines {
  private waiting: Promise<LiveTransport> | null = null;
  /** How many projects have one now. */
  private taken = 0;

  /** `wanted`: whether the app has a live preview at all now. */
  constructor(private readonly wanted: () => boolean = () => true) {}

  /** A folder was opened: its first project will want one. */
  ready(start: Start) {
    if (this.taken === 0 && !this.waiting) this.keep(start());
  }

  private keep(engine: Promise<LiveTransport>) {
    this.waiting = engine;
    const gone = () => {
      if (this.waiting === engine) this.waiting = null;
    };
    // One that can't start, or breaks down while it waits, is nobody's: the next project starts its own and hears why.
    engine.then((e) => e.onExit(gone), gone);
  }

  /** This engine once it has said that it `left` its project; one that doesn't is stuck, and ends. */
  private async left(engine: LiveTransport, left: number): Promise<LiveTransport> {
    try {
      await new Promise<void>((done, stuck) => {
        const limit = setTimeout(() => stuck(new Error("the live engine did not let go of its project")), LEAVE_MS);
        engine.onExit(() => (clearTimeout(limit), stuck(new Error("the live engine stopped"))));
        engine.onLine((line) => {
          try {
            const said = JSON.parse(line) as { id?: number; closed?: object };
            if (said.closed && said.id === left) (clearTimeout(limit), done());
          } catch {
            // Not a line for this.
          }
        });
      });
      return engine;
    } catch (e) {
      void engine.close();
      throw e;
    }
  }

  /** The one waiting, or a new one, for a project in `folder`. Closed as `left`, it waits for the next project. */
  async take(start: Start, folder?: string): Promise<LiveTransport> {
    const mine = this.waiting;
    this.waiting = null;
    this.taken++;
    let open = true;
    const left = () => {
      if (open) this.taken--;
      open = false;
    };
    try {
      // One that turned out not to be fit is replaced here.
      const engine = await (mine ? mine.catch(start) : start());
      // One that broke down is not in use any more.
      engine.onExit(left);
      return {
        ...engine,
        // What it says to the next project is not this one's.
        onLine: (cb) => engine.onLine((line) => open && cb(line)),
        open: (id, line, bytes) => engine.open(id, line, bytes, folder),
        close: async (id) => {
          const running = open;
          left();
          if (id !== undefined && running && this.taken === 0 && !this.waiting && this.wanted()) this.keep(this.left(engine, id));
          else if (running || id === undefined) await engine.close();
        },
      };
    } catch (e) {
      left();
      throw e;
    }
  }

  /** Close the one waiting. */
  drop() {
    void this.waiting?.then((engine) => engine.close()).catch(() => {});
    this.waiting = null;
  }
}
