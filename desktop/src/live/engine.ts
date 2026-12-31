/**
 * The page's hand on the live preview's engine (docs/live-preview.md of the engine): starts it, opens the project, asks
 * for the newest place only, and says which picture is on screen. Whatever goes wrong here is never an error the user
 * sees: `covers` goes false and the viewer shows what it shows without a live engine.
 */
import { note } from "../adapter/host/note";
import { layout, SharedFrames, StreamFrames, type LiveFrame, type LiveSource } from "./frames";
import { mirror } from "./mirror";
import { Pace, PART, type Drawn, type Quality } from "./quality";
import { LiveView } from "./view";

/** The live engine's process. */
export interface LiveTransport {
  send(line: string): Promise<void> | void;
  onLine(cb: (line: string) => void): unknown;
  onExit(cb: (code: number | null, stderrTail: string) => void): unknown;
  /** `left`: it did all it was asked, and was told by the line with this id that the project is left. Once it says so another may have it. */
  close(left?: number): Promise<void> | void;
  /** Send the `open` line `id`, for a project in `folder`, with `bytes` of memory shared with this page: that memory, or null for a local connection. */
  open(id: number, line: string, bytes: number, folder?: string): Promise<ArrayBuffer | null>;
  /** That memory is not read any more. */
  release?(memory: ArrayBuffer): void;
}

/** What the viewer should show. */
export interface LivePlace {
  /** The project's file, from the engine's root. */
  project: string;
  /** One scene of the film, shown alone with its own first frame; absent for the film. */
  sequence?: string;
  revision: number;
  /** Another one when another film has taken the file's place: its revisions are not the last one's. */
  copy?: number;
  frame: number;
  playing: boolean;
  /** Frames in a second. */
  fps: number;
  /** The film's own size, and the size the viewer shows it at, in device pixels. */
  film: { width: number; height: number };
  view: { width: number; height: number };
}

/** The largest frames asked for, in pixels: full HD, of which the ring holds enough. */
const MOST_PIXELS = 1920 * 1080;
/** While a paused playhead moves, the next place waits for the picture of the last, else a scrub faster than the engine shows nothing. No longer than this (ms). */
const PATIENCE_MS = 1500;
/**
 * A picture asked for that doesn't come (ms): the one before may be from before an edit, so it stands no longer than
 * this, and the viewer shows its own. One that comes after all is shown.
 */
const LATE_MS = 4000;
/** An `open` is answered in this time (ms), also by an engine that only starts on a busy computer; one that isn't is stuck. */
const OPEN_MS = 15_000;
/** Starting again: this often, and not for places that failed in a row. */
const MOST_STARTS = 3;
const MOST_FAILURES = 3;

/** The last id given to a request. An engine goes from project to project and only listens to ids that go up. */
let ids = 0;

/** What is shown: the film, or one of its scenes. */
const shownIn = (p: LivePlace) => (p.sequence === undefined ? p.project : `${p.project}?${p.sequence}`);

const even = (v: number) => Math.max(2, Math.round(v / 2) * 2);
const fit = (w: number, h: number, scale: number) => ({ width: even(w * Math.min(1, scale)), height: even(h * Math.min(1, scale)) });

/** The largest frame to open for, and the one to ask for: the viewer's size, never more than the film's own. */
export function sizes(film: LivePlace["film"], view: LivePlace["view"]) {
  const most = fit(film.width, film.height, Math.sqrt(MOST_PIXELS / (film.width * film.height)));
  const asked = fit(film.width, film.height, view.width / film.width);
  return { most, asked: { width: Math.min(most.width, asked.width), height: Math.min(most.height, asked.height) } };
}

type Said = { id: number; opened?: { stream?: string }; ended?: object; closed?: object; failed?: { code: string; message: string } };
type Request = { id: number; key: string; /** The same without the quality. */ sharp: string; play: boolean; frame: number; since: number; answered: boolean; late?: boolean; /** The engine can't go on from here: "soon" while frames it drew before still wait. */ failed?: "soon" | "now"; /** Its code for that. */ why?: string };

export class LiveEngine {
  /** The frame on screen, of the open project. Null before the first. */
  shown: LiveFrame | null = null;
  readonly counts = { shown: 0, skipped: 0, failed: 0 };
  /** How the frames come, once a project is open. */
  way: "shared memory" | "local connection" | null = null;

  private engine: LiveTransport | null = null;
  private starting = false;
  private starts = 0;
  private failures = 0;
  /** The opens it has not answered yet, each with its time limit. It answers none that a newer one has overtaken. */
  private opens = new Map<number, ReturnType<typeof setTimeout>>();
  /** Something went wrong with it, whatever it was. */
  private faulty = false;
  private wanted: LivePlace | null = null;
  /** What is open: ready once the engine has said so and its frames have a way here. */
  private opened: { key: string; id: number; ready: boolean } | null = null;
  private asked: Request | null = null;
  private source: LiveSource | null = null;
  private view: LiveView | null = null;
  private stream: AbortController | null = null;
  private closed = false;
  private redraw = false;
  /** The canvas lost its picture, and has had none since: there is nothing on it to stay behind another. */
  blank = false;
  private memory: ArrayBuffer | null = null;
  /** Set by who calls tick: called when there may be something to draw again (`busy`). */
  wake: () => void = () => {};
  /** The project whose picture `shown` is. */
  private of: string | null = null;
  private quality: Quality = "full";
  /** What Auto goes by: how the film keeps up while it plays. */
  private pace = new Pace();
  /** The frame the clock was at when that was last looked at. */
  private paced: number | null = null;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly start: () => Promise<LiveTransport>,
    /** Called when `covers` or the frame on screen may have changed. */
    private readonly changed: () => void,
    private readonly now: () => number = () => performance.now(),
  ) {
    // Heard for as long as the canvas is here, with an engine or between two: a driver that starts again takes both.
    canvas.addEventListener("webglcontextlost", this.lost);
    canvas.addEventListener("webglcontextrestored", this.restored);
  }

  private readonly lost = (e: Event) => {
    // Without this the browser never gives it back.
    e.preventDefault();
    this.blank = true;
    note("live preview: canvas lost");
    this.view?.lost();
    this.drop();
    this.asked = null;
    this.changed();
  };

  private readonly restored = () => {
    note("live preview: canvas back");
    this.view?.start();
    // The picture is asked for anew: its frame may be gone.
    this.asked = null;
    this.go();
    this.changed();
  };

  /** Whether the canvas has the picture to show: the newest right one there is. */
  get covers(): boolean {
    return !this.closed && !!this.engine && !!this.wanted && !!this.shown && this.of === shownIn(this.wanted) && this.failures === 0 && !!this.view?.works;
  }

  /** Whether tick has anything to do: it plays, or a picture asked for is still to come. */
  get busy(): boolean {
    const [w, a] = [this.wanted, this.asked];
    if (this.closed || !w || !this.source || !this.view?.works) return false;
    if (w.playing || this.redraw) return true;
    if (!a || a.failed || this.failures >= MOST_FAILURES) return false;
    // A soft first look is followed by the sharp one.
    return a.frame !== w.frame || !this.shown || this.shown.request !== a.id || this.shown.part !== 1;
  }

  /** What a picture is drawn at that is seen for a moment: as the film plays, or under a hand that scrubs. */
  get draws(): Drawn {
    return this.quality === "auto" ? this.pace.quality : this.quality;
  }

  /** From the next picture on. The one on screen stays until that is there, and the sound goes on. */
  prefer(quality: Quality) {
    if (quality === this.quality) return;
    this.quality = quality;
    this.pace = new Pace();
    this.go();
    this.changed();
  }

  /** Show this place, or nothing (null): something the engine doesn't have, or a viewer nobody sees. */
  show(place: LivePlace | null) {
    if (this.closed) return;
    const was = this.wanted;
    this.wanted = place;
    if (!place) {
      if (was && this.asked) this.send({ do: "rest", id: ++ids });
      this.asked = null;
      // Whatever is changed meanwhile, this picture is not shown again as if it were right.
      this.drop();
      return this.changed();
    }
    // An edit, or another project, may well draw what the last one could not.
    if (was?.revision !== place.revision || shownIn(was) !== shownIn(place)) this.failures = 0;
    // What was too much for the last film need not be for this one.
    if (was && was.project !== place.project) this.pace = new Pace();
    if (this.of !== null && this.of !== shownIn(place)) this.drop();
    if (was?.project === place.project && was.copy !== place.copy) {
      this.failures = 0;
      this.asked = null;
      this.drop();
    }
    this.go();
    this.changed();
  }

  /** Try again what could not be drawn: what stood in the way is gone. */
  retry() {
    this.failures = 0;
    this.asked = null;
    this.go();
    this.wake();
  }

  /** Draw the picture on screen once more, for a mirror that has just come. */
  again() {
    this.source?.forget();
    this.redraw = true;
    this.wake();
  }

  private drop() {
    [this.of, this.shown] = [null, null];
  }

  /** On every animation frame, with the frame the sound is at. */
  tick(frame: number) {
    const w = this.wanted;
    if (this.closed || !w || !this.view?.works || !this.source) return;
    if (this.asked?.play) {
      // Back, or far ahead: a jump, which the engine is asked for anew.
      const { frame: last } = this.asked;
      if (frame < last || frame > last + w.fps) {
        this.wanted = { ...w, frame };
        return this.go();
      }
      this.asked.frame = frame;
      this.source.at(frame);
    }
    this.redraw = false;
    const f = this.view.tick();
    if (f) {
      // In the same moment: a canvas drawn with the card is empty again once the page has shown it.
      mirror.take?.(this.canvas);
      if (this.shown && f.request === this.shown.request && f.frame > this.shown.frame) this.counts.skipped += f.frame - this.shown.frame - 1;
      this.counts.shown++;
      this.shown = f;
      this.blank = false;
      this.of = shownIn(w);
      // Frames drawn before the one that can't be don't make it right.
      if (!this.asked?.failed) this.failures = 0;
      if (this.asked?.id === f.request) Object.assign(this.asked, { answered: true, since: this.now() });
      this.changed();
    } else if (this.asked?.failed === "soon" && (!this.shown || this.shown.request !== this.asked.id || frame > this.shown.frame)) {
      // The clock is past the last frame it drew.
      this.asked.failed = "now";
      this.fail(this.asked.why);
    }
    this.keepPace(frame, !!f);
    this.watch(frame);
    // What a scrub left waiting.
    if (!w.playing) this.go();
  }

  /** Auto: whether the clock's frames come in time. By those it has shown them for, as a screen may be slower than the film. */
  private keepPace(frame: number, picture: boolean) {
    if (this.quality !== "auto" || !this.asked?.play || this.asked.failed || !this.shown || this.shown.request !== this.asked.id) return void (this.paced = null);
    // The first picture of a request: it begins here.
    if (this.paced === null) this.pace.begins(this.now());
    else if (frame !== this.paced && this.pace.saw(this.now(), picture)) {
      note(`live preview: drawn at ${this.pace.quality}`);
      this.wanted = { ...this.wanted!, frame };
      this.go();
      this.changed();
    }
    this.paced = frame;
  }

  /** Step aside for a picture that is overdue: a first one, or while playing the next the clock has reached. */
  private watch(frame: number) {
    const a = this.asked;
    const due = a && (!a.answered || (a.play && !!this.shown && frame > this.shown.frame));
    if (!due) return void (a?.play && a.answered && (a.since = this.now()));
    if (a.late || this.now() - a.since < LATE_MS) return;
    a.late = true;
    this.fail("no picture came in time");
  }

  close() {
    this.closed = true;
    this.canvas.removeEventListener("webglcontextlost", this.lost);
    this.canvas.removeEventListener("webglcontextrestored", this.restored);
    this.stream?.abort();
    this.letGo();
    // Only one that has answered all there was to answer, and never had a fault, goes to the next project.
    const a = this.asked;
    const overdue = !!a && !a.answered && this.now() - a.since >= LATE_MS;
    const left = this.opens.size || overdue || this.faulty ? undefined : ++ids;
    if (left !== undefined) this.send({ do: "close", id: left });
    this.answered(Infinity);
    void this.engine?.close(left);
    this.engine = null;
  }

  /** Nothing is read or drawn from here on: the memory the engine shares and the card's go back. */
  private letGo() {
    this.view?.close();
    this.view = null;
    this.source = null;
    if (this.memory) this.engine?.release?.(this.memory);
    this.memory = null;
  }

  private send(line: object) {
    // A write that fails is a process that ended: onExit tells.
    void Promise.resolve(this.engine?.send(JSON.stringify(line))).catch(() => {});
  }

  /** Bring the engine to what is wanted, by one step. */
  private go() {
    const w = this.wanted;
    if (!w || this.closed || this.failures >= MOST_FAILURES) return;
    if (!this.engine) return void this.begin();
    const { most, asked } = sizes(w.film, w.view);
    const film = `${shownIn(w)} ${most.width}x${most.height}`;
    if (this.opened?.key !== film) return void this.open(film, w, most);
    // Without a canvas to draw on nothing is asked for: its return asks.
    if (!this.opened.ready || !this.source || !this.view?.works) return;
    const quality = PART[this.draws];
    const sharp = `${w.revision} ${asked.width}x${asked.height}`;
    const key = `${sharp} ${quality}`;
    const last = this.asked;
    // The sharp picture of this place is on screen: another quality is for the next one that is only seen for a moment.
    if (last && !w.playing && !last.play && last.frame === w.frame && last.sharp === sharp && this.shown?.request === last.id && this.shown.part === 1) return;
    if (last && last.key === key && last.play === w.playing) {
      if (w.playing ? w.frame >= last.frame && w.frame <= last.frame + w.fps : w.frame === last.frame) return;
      if (!w.playing && !last.answered && this.now() - last.since < PATIENCE_MS) return;
    }
    const id = ++ids;
    this.asked = { id, key, sharp, play: w.playing, frame: w.frame, since: this.now(), answered: false };
    this.source.ask(id, w.frame);
    this.wake();
    this.send({ do: w.playing ? "play" : "show", id, frame: w.frame, revision: w.revision, ...asked, ...(quality < 1 && { quality }) });
  }

  private async begin() {
    if (this.starting || this.starts >= MOST_STARTS) return;
    this.starting = true;
    this.starts++;
    try {
      const engine = await this.start();
      if (this.closed) return void engine.close();
      this.engine = engine;
      engine.onLine((line) => this.engine === engine && this.hear(line));
      engine.onExit(() => {
        if (this.engine !== engine) return;
        this.stopped();
        this.changed();
        this.go();
      });
    } catch {
      // No such engine, or one that can't start: the viewer goes on without it.
      note("live preview: its engine can't start");
      this.starts = MOST_STARTS;
    } finally {
      this.starting = false;
    }
    this.go();
  }

  /** All opens up to this one have their answer, or need none any more. */
  private answered(id: number) {
    for (const [open, limit] of this.opens) {
      if (open > id) continue;
      clearTimeout(limit);
      this.opens.delete(open);
    }
  }

  /** It has not answered this `open`: it is stuck, and another one takes its place. */
  private stuck(engine: LiveTransport) {
    if (this.engine !== engine || this.closed) return;
    void engine.close();
    this.stopped();
    this.fail("opening took too long");
    this.go();
  }

  private stopped() {
    this.answered(Infinity);
    this.letGo();
    this.engine = null;
    // Its picture stands still from now on: the viewer's own plays until a new engine has drawn one.
    this.drop();
    this.opened = this.asked = null;
    this.stream?.abort();
  }

  private async open(key: string, { project, sequence }: LivePlace, size: { width: number; height: number }) {
    const engine = this.engine!;
    const id = ++ids;
    const mine = { key, id, ready: false };
    this.opened = mine;
    this.asked = null;
    this.opens.set(id, setTimeout(() => this.stuck(engine), OPEN_MS));
    const memory = await engine.open(id, JSON.stringify({ do: "open", id, project, ...(sequence === undefined ? {} : { sequence }), ...size }), layout(size.width, size.height)?.bytes ?? 0).catch(() => null);
    if (this.opened !== mine || this.closed) return void (memory && engine.release?.(memory));
    if (memory) {
      this.use(new SharedFrames(memory), "shared memory");
      this.memory = memory;
    }
    this.go();
  }

  private use(source: LiveSource, way: NonNullable<LiveEngine["way"]>) {
    if (this.way !== way) note(`live preview: frames through ${way}`);
    this.way = way;
    this.letGo();
    this.source = source;
    this.view = new LiveView(this.canvas, source);
    // What was asked for meanwhile was asked of the source before.
    this.asked = null;
  }

  private hear(line: string) {
    let said: Said;
    try {
      said = JSON.parse(line) as Said;
    } catch {
      return;
    }
    if (said.opened || said.failed) this.answered(said.id);
    if (said.opened && said.id === this.opened?.id) {
      const mine = this.opened;
      if (said.opened.stream) {
        const frames = new StreamFrames((frame) => this.send({ do: "at", frame }));
        this.use(frames, "local connection");
        const stop = (this.stream = new AbortController());
        const read = async (from: string) => {
          const { body } = await fetch(from, { signal: stop.signal });
          if (body) await frames.read(body);
        };
        void read(said.opened.stream)
          .catch(() => {})
          .finally(() => {
            // A connection that ended without another having been asked for: open again.
            if (this.opened !== mine || this.closed) return;
            this.opened = null;
            this.fail("the connection ended");
          });
      }
      mine.ready = true;
      this.go();
    } else if (said.failed && said.id === this.opened?.id) {
      this.opened = null;
      this.fail(`opening, ${said.failed.code}`);
    } else if (said.failed && this.asked && said.id === this.asked.id && !this.asked.failed) {
      // Playing, the frames before it may still wait: they are shown up to the last.
      this.asked.failed = this.asked.play ? "soon" : "now";
      this.asked.why = said.failed.code;
      if (!this.asked.play) this.fail(said.failed.code);
    }
  }

  /** This place, or the opening, can't be had: the viewer shows its own picture, and the next place is tried. */
  private fail(why = "no code") {
    // A code or fixed words: what the engine says besides can name files.
    // With where in the film, and whether the engine had shown anything since it was asked: its own lines begin when it does.
    const [a, s] = [this.asked, this.shown];
    note(`live preview steps aside: ${why}${a ? `; ${a.play ? "playing" : "still"} ${a.id} at frame ${a.frame}, the last picture ${s ? `frame ${s.frame} of ${s.request}` : "none"}, waiting ${Math.round(this.now() - a.since)} ms` : ""}`);
    this.counts.failed++;
    this.faulty = true;
    this.failures++;
    if (this.asked) this.asked.answered = true;
    // It stays behind what the viewer shows now, and is never taken for the right one again.
    this.drop();
    this.changed();
  }
}
