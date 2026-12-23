import type { LiveTransport } from "./engine";

type Start = () => Promise<LiveTransport>;

/**
 * The live engines of the whole app. One is started before it is asked for, as the graphics card takes most of a second
 * to start, and only while no project uses one. There is never more than one waiting, whichever folders are open: an
 * engine works in one folder, so the newest folder's takes the place of another's.
 */
export class LiveEngines {
  private waiting: { start: Start; engine: Promise<LiveTransport> } | null = null;
  /** How many projects have one now. */
  private taken = 0;

  /** The folder `start` is for was opened: its first project will want one. */
  ready(start: Start) {
    if (this.taken > 0 || this.waiting?.start === start) return;
    this.drop();
    const engine = start();
    // Whoever takes it hears that it couldn't start.
    engine.catch(() => {});
    this.waiting = { start, engine };
  }

  /** The one waiting for this folder, or a new one. It ends with the project; no other gets ready then. */
  async take(start: Start): Promise<LiveTransport> {
    const mine = this.waiting?.start === start ? this.waiting.engine : null;
    if (mine) this.waiting = null;
    else this.drop();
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
        close: async () => {
          left();
          await engine.close();
        },
      };
    } catch (e) {
      left();
      throw e;
    }
  }

  /** Close the one waiting; with `start`, only that folder's. */
  drop(start?: Start) {
    if (!this.waiting || (start && this.waiting.start !== start)) return;
    void this.waiting.engine.then((engine) => engine.close()).catch(() => {});
    this.waiting = null;
  }
}
