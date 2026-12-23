import type { LiveTransport } from "./engine";

type Start = () => Promise<LiveTransport>;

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

  /** The one waiting, or a new one, for a project in `folder`. Closed `well`, it waits for the next project. */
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
      const engine = await (mine ?? start());
      // One that broke down is not in use any more.
      engine.onExit(left);
      return {
        ...engine,
        // What it says to the next project is not this one's.
        onLine: (cb) => engine.onLine((line) => open && cb(line)),
        open: (id, line, bytes) => engine.open(id, line, bytes, folder),
        close: async (well) => {
          const running = open;
          left();
          if (well && running && this.taken === 0 && !this.waiting && this.wanted()) this.keep(Promise.resolve(engine));
          else if (running || !well) await engine.close();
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
