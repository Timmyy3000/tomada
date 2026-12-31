import { useEffect } from "react";
import { create } from "zustand";
import { dragging } from "../../app/externalChanges";
import { joined, workOf, type Mark, type Trace, type Work } from "../../domain/agentWork";
import { PERSON, whoOf } from "../../domain/history";
import type { BroughtStep } from "../../adapter/client";
import { scenesIn, wholeFilm } from "../../domain/scenes";
import type { Clip, Frames, Id, Project } from "../../domain/types";
import { filmOf, sceneOf } from "../../domain/versions";
import { useEditorApi, type EditorState } from "../../state/store";
import { addEdit, forgetEdits } from "../preview/edits";
import { soundName } from "../mixer/levels";
import { isAudioTrack } from "./trackStyle";

/*
 * An agent at work, as the timeline shows it: what just changed is white with a shimmer and cools down, and a line says
 * who did what. It is all worked out from the film before and after; the engine is asked nothing.
 */

/** How long a change is seen, and until when its name is dark on it (AgentMarks.module.css has the rest). */
export const LIT_MS = 7000;
export const INK_MS = 4900;
/** Where something was goes sooner. */
export const TRACE_MS = 3200;
/** Without a change for this long, the line sums up. */
export const QUIET_MS = 20_000;
/** More than this at once is white without a shimmer: each one that moves costs the graphics card a layer. */
const MOST = 60;
/** While the film plays, more than this at once is one lit stretch a row. */
const FEW = 12;
/** And it is worked out when the page has a moment, or after this long (ms). */
const LATE_MS = 500;
/** A stretch of sound draws its waveform once more: it counts for this many. */
const LEVEL_COST = 6;
/** The steps the line lists. */
const LISTED = 5;

export interface Lit extends Mark {
  /** When it changed, in ms, and by which step. */
  at: number;
  n: number;
  calm: boolean;
}
export interface Step {
  n: number;
  says: string;
  ids: string[];
  span?: [Frames, Frames] | undefined;
  /** Where it was done, when that isn't what is open: a scene, or null for the film. */
  scene?: Id | null | undefined;
}
/** A trace on the row it was on, which can be another one by now. */
export interface PlacedTrace extends Trace {
  key: string;
  n: number;
  top: number;
  height: number;
}

/** What the one who made a change calls itself; null for several, undefined when that isn't known. */
type By = string | null | undefined;

export interface Stretch {
  top: number;
  height: number;
  start: Frames;
  end: Frames;
}

interface AgentWork {
  by: By;
  /** The newest first. */
  steps: Step[];
  /** All it did since the line came. */
  count: number;
  /** When the newest was, in ms. */
  last: number;
  quiet: boolean;
  marks: ReadonlyMap<string, Lit>;
  traces: readonly PlacedTrace[];
  /** Where many pieces changed at once while the film played: one a row, of the newest step only. */
  stretches: readonly Stretch[];
  /** Everything it touched, for Show them. */
  touched: ReadonlyMap<string, Mark>;
  /** The timeline goes where it works. */
  following: boolean;
  /** Where the timeline is asked to go: a new object each time. A piece can be long, and `span` is where in the film. */
  going: { ids: ReadonlySet<string>; span?: Step["span"] } | null;
}

const NOTHING = { by: undefined, steps: [], count: 0, last: 0, quiet: false, marks: new Map(), traces: [], stretches: [], touched: new Map(), going: null } satisfies Partial<AgentWork>;
export const useAgentWork = create<AgentWork>()(() => ({ ...NOTHING, following: false }));
const { getState: get, setState: set } = useAgentWork;

export const useLit = (id: string) => useAgentWork((s) => s.marks.get(id));

/** The agent's name in the line: short, as people say it. */
export function shortName(by: string): string {
  const who = whoOf(by);
  return who === "claude" ? "Claude" : who === "codex" ? "Codex" : by.startsWith(PERSON) ? "An agent" : by;
}

/** Who made these steps. "you" is the person, in another window. */
function makerOf(steps: readonly BroughtStep[] | undefined): By {
  if (!steps?.length) return undefined;
  const names = new Set(steps.map((s) => (whoOf(s.author) === "you" ? PERSON : shortName(s.author))));
  return names.size === 1 ? steps[0]!.author : null;
}

/** `marks` and `more`, the marks of one piece joined. */
const together = (marks: ReadonlyMap<string, Mark>, more: Iterable<readonly [string, Mark]>) => {
  const out = new Map(marks);
  for (const [id, m] of more) out.set(id, joined(out.get(id), m));
  return out;
};

/** What each update of this project lit up, by its steps: a turn in the chat finds its own among them. The newest last. */
let landings: { steps: readonly number[]; marks: ReadonlyMap<string, Mark> }[] = [];
const KEPT = 500;
/** Until when the person is looking around by themselves, in ms: Follow waits. */
let looking = 0;
const LOOK_MS = 4000;
const looksAround = () => void (looking = Date.now() + LOOK_MS);

let n = 0;
let quiet: ReturnType<typeof setTimeout> | undefined;

/** Marks one by one, or with too many of them in one step the stretch they are in: each is drawn and fades by itself. */
function squeezed(marks: ReadonlyMap<string, Mark>): ReadonlyMap<string, Mark> {
  const count = [...marks.values()].reduce((sum, m) => sum + (m.keys?.length ?? 0) + (m.parts?.length ?? 0) * (m.level ? LEVEL_COST : 1), 0);
  if (count <= MOST) return marks;
  return new Map(
    [...marks].map(([id, m]) => {
      const at = m.keys ?? m.parts?.flat();
      if (!at || at.length < 3) return [id, m];
      const [from, to] = at.reduce(([a, b], x) => [Math.min(a, x), Math.max(b, x)], [Infinity, -Infinity]);
      return [id, { ...(m.level ? { level: true } : {}), parts: [[from, to]] }];
    }),
  );
}

/** Lights up `all` as step `step`, and puts them out again. */
function light(all: ReadonlyMap<string, Mark>, step: number): void {
  const marks = squeezed(all);
  const at = Date.now();
  const calm = marks.size > MOST;
  set((s) => ({ marks: new Map([...s.marks, ...[...marks].map(([id, m]) => [id, { ...m, at, n: step, calm }] as const)]) }));
  setTimeout(() => {
    const left = [...get().marks].filter(([, m]) => m.n !== step);
    if (left.length !== get().marks.size) set({ marks: new Map(left) });
  }, LIT_MS);
}

/** The row each piece is on, by its id: where it is and how tall. Reads no layout: rows are placed by their style. */
function rowsNow(): Map<string, { top: number; height: number }> {
  const rows = new Map<string, { top: number; height: number }>();
  const at = new Map<HTMLElement, { top: number; height: number }>();
  for (const el of document.querySelectorAll<HTMLElement>("[data-timeline-content] :is([data-clip-id], [data-layers], [data-cue])")) {
    const row = el.closest<HTMLElement>("[data-track-id], [data-layer-row], [data-captions]");
    if (!row) continue;
    const place = at.get(row) ?? { top: parseFloat(row.style.top), height: parseFloat(row.style.height) };
    at.set(row, place);
    // An open group is on its own row and its contents on theirs: the innermost is where the piece itself is.
    for (const id of (el.dataset.clipId ?? el.dataset.cue ?? el.dataset.layers!).split(" ")) rows.set(id, place);
  }
  return rows;
}

/** Where many pieces are, as one stretch a row. */
function stretched(work: Work): Stretch[] {
  const rows = rowsNow();
  const out = new Map<object, Stretch>();
  for (const id of work.marks.keys()) {
    const [row, at] = [rows.get(id), work.spans!.get(id)!];
    if (!row) continue;
    const had = out.get(row);
    out.set(row, { ...row, start: Math.min(at.start, had?.start ?? Infinity), end: Math.max(at.end, had?.end ?? 0) });
  }
  return [...out.values()];
}

/** Where the traces' pieces are drawn, before the timeline shows the change. */
function placed(traces: readonly Trace[], step: number): PlacedTrace[] {
  if (!traces.length) return [];
  const rows = rowsNow();
  const out = new Map<string, PlacedTrace>();
  for (const t of traces) {
    const row = rows.get(t.of);
    if (!row) continue;
    const { top, height } = row;
    // The words of one line that all moved leave one outline, not one each on top of the others.
    const near = [...out.values()].find((o) => o.top === top && !o.cut && !t.cut && t.start <= o.end && t.end >= o.start);
    if (near) {
      near.start = Math.min(near.start, t.start);
      near.end = Math.max(near.end, t.end);
    } else {
      const key = `${step}:${out.size}`;
      out.set(key, { ...t, key, n: step, top, height });
    }
  }
  return [...out.values()].slice(0, MOST);
}

/** Where something was done, as it is said: "the film", "scene 4", "scenes 4 and 7", "5 scenes". */
function placeName(project: Project, scenes: readonly (Id | null)[]): string {
  const placed = scenesIn(wholeFilm(project));
  const n = scenes.flatMap((id) => (id === null ? [] : [placed.find((s) => s.scene.id === id)?.n ?? 0])).sort((a, b) => a - b);
  if (!n.length) return "the film";
  if (n.includes(0)) return n.length === 1 ? "a scene" : `${n.length} scenes`;
  return n.length === 1 ? `scene ${n[0]}` : n.length === 2 ? `scenes ${n[0]} and ${n[1]}` : `${n.length} scenes`;
}
/** The clips that show these scenes, where the film is open. */
const showing = (project: Project, scenes: readonly (Id | null)[]) => (sceneOf(project.id) === null ? scenesIn(project.sequence).filter((s) => scenes.includes(s.scene.id)) : []).map((s) => s.clip);
const spanOf = (clips: readonly Clip[]): Step["span"] => (clips.length ? [Math.min(...clips.map((c) => c.start)), Math.max(...clips.map((c) => c.start + c.duration))] : undefined);

/** The person went into a scene, or back: the line goes on, and says of each step where it was. */
function elsewhereNow(project: Project, was: Project): void {
  clearTimeout(quiet);
  const [here, there] = [sceneOf(project.id), sceneOf(was.id)];
  const steps = get().steps.map((s): Step => {
    const at = s.scene === undefined ? there : s.scene;
    const says = s.scene === undefined && !s.says.startsWith("in ") ? `in ${placeName(project, [there])}: ${s.says}` : s.says;
    const clips = at === here ? [] : showing(project, [at]);
    return { n: s.n, says, ids: clips.map((c) => c.id), span: spanOf(clips), ...(at === here ? {} : { scene: at }) };
  });
  const { by, count, last } = get();
  set({ ...NOTHING, ...(steps.length ? { by, steps, count, last, touched: new Map(steps.flatMap((s) => s.ids.map((id) => [id, {}] as const))) } : {}) });
  if (steps.length) quiet = setTimeout(() => set({ quiet: true }), Math.max(0, last + QUIET_MS - Date.now()));
}

/** Forgets it all: the line was closed, the person went on editing, or another project is open. */
export function forgetAgentWork(): void {
  clearTimeout(quiet);
  if (get().steps.length || get().marks.size || get().traces.length || get().stretches.length) set(NOTHING);
}

/** The line was closed: the timeline follows nobody. */
export function closeAgentWork(): void {
  forgetAgentWork();
  set({ following: false });
}

/** Lights up what these steps changed, and nothing anyone else did. */
export function lightSteps(steps: readonly number[]): void {
  const mine = new Set(steps);
  const marks = together(new Map(), landings.filter((l) => l.steps.every((s) => mine.has(s))).flatMap((l) => [...l.marks]));
  if (marks.size) light(marks, ++n);
}

/** Goes to a step, or to everything it did, and lights that up again. */
export function showAgain(ids: readonly string[], span?: Step["span"]): void {
  const { touched } = get();
  light(new Map(ids.map((id) => [id, touched.get(id) ?? {}])), ++n);
  set({ going: { ids: new Set(ids), span } });
}

/**
 * `late`: the film plays, and shows the change already. Then nothing moves, and nothing is drawn that needs the
 * timeline as it was. `over`: the person has edited since, so it is only kept for its turn in the chat. Gives where
 * Follow goes for it: a scene, null for the film, undefined for nowhere else.
 */
function land({ from, to, steps }: NonNullable<EditorState["landed"]>, project: Project, playhead: Frames, still: boolean, { late = false, over = false } = {}): Id | null | undefined {
  const by = makerOf(steps);
  // Tomada open twice: the person went on editing in the other one.
  if (by && whoOf(by) === "you") return void forgetAgentWork();
  const here = workOf(from, to, project.media, (t, all) => soundName(t, all.filter(isAudioTrack)));
  // In another scene than the one that is open, or in the film around it: the timeline has only the scene's own clip to show.
  const away = [...new Set((steps ?? []).map((s) => s.scene ?? null))].filter((s) => s !== sceneOf(project.id));
  if (!here && !away.length) return;
  const clips = showing(project, away);
  const seen = clips.map((c) => [c.id, {}] as const);
  const work: Work = here ? { ...here, marks: new Map([...here.marks, ...seen]), ids: [...here.ids, ...clips.map((c) => c.id)] } : { marks: new Map(seen), traces: [], says: `in ${placeName(project, away)}`, ids: clips.map((c) => c.id) };
  const span = here ? here.span : spanOf(clips);
  const scene = here ? undefined : away[0];
  // The floating preview marks it in the film, whatever the person does next.
  if (span) addEdit({ from: span[0], to: span[1], says: `${by ? shortName(by) : "An agent"} ${work.says}` }, playhead);
  if (steps?.length) landings = [...landings, { steps: steps.map((x) => x.revision), marks: work.marks }].slice(-KEPT);
  if (over) return;
  if (get().steps.length && get().by !== by) forgetAgentWork();
  const step = ++n;
  const s = get();
  set({
    by,
    steps: [{ n: step, says: work.says, ids: work.ids, span, ...(here ? {} : { scene }) }, ...s.steps].slice(0, LISTED),
    count: s.count + 1,
    last: Date.now(),
    quiet: false,
    // The rows can be others now.
    stretches: [],
    traces: late ? s.traces : [...s.traces, ...placed(work.traces, step)],
    touched: together(s.touched, work.ids.map((id) => [id, work.marks.get(id) ?? {}] as const)),
    ...(s.following && still && span ? { going: { ids: new Set(work.ids), span } } : {}),
  });
  if (late && here && work.marks.size > FEW) {
    const stretches = stretched(work);
    set({ stretches });
    setTimeout(() => get().stretches === stretches && set({ stretches: [] }), LIT_MS);
  } else light(work.marks, step);
  if (work.traces.length && !late) setTimeout(() => set((x) => ({ traces: x.traces.filter((t) => t.n !== step) })), TRACE_MS);
  clearTimeout(quiet);
  quiet = setTimeout(() => set({ quiet: true }), QUIET_MS);
  return s.following && still ? scene : undefined;
}

/** Once the page has drawn what it must, and has a moment. */
const whenIdle = (then: () => void) => {
  if (typeof requestIdleCallback === "function") requestIdleCallback(then, { timeout: LATE_MS });
  else setTimeout(then, 0);
};

/** Watches the open film for what others do to it. The person's own next edit ends what is shown. */
export function useWatchAgentWork(): void {
  const api = useEditorApi();
  useEffect(() => {
    landings = [];
    forgetAgentWork();
    /** Counts what ended all that was shown. */
    let ended = 0;
    const end = () => {
      ended++;
      forgetAgentWork();
    };
    let gone = false;
    // Not the scroll itself: the timeline's own going somewhere is one too.
    // Its scrollbars are beside what scrolls.
    const inTimeline = (e: Event) => e.target instanceof Element && e.target.closest("[data-overlay-scroll]")?.querySelector("[data-timeline-scroller]") && looksAround();
    // Typing, not where the focus is: after a message is sent it stays in the message box.
    const typed = (e: Event) => !(e.target instanceof Element && e.target.matches("[type=range]")) && looksAround();
    window.addEventListener("input", typed, true);
    const events = ["wheel", "pointerdown", "pointerup", "touchmove"] as const;
    for (const e of events) window.addEventListener(e, inTimeline, { capture: true, passive: true });
    const stop = api.subscribe((s, was) => {
      // Another project, or another film in its file: what was done in the last one isn't there.
      if (s.project?.id !== was.project?.id || s.replaced !== was.replaced) {
        landings = [];
        // Into a scene of the same film, or back.
        if (s.project && was.project && s.replaced === was.replaced && filmOf(s.project.id) === filmOf(was.project.id)) {
          forgetEdits();
          ended++;
          return elsewhereNow(s.project, was.project);
        }
        forgetEdits();
        ended++;
        return closeAgentWork();
      }
      if (s.zoom !== was.zoom) looksAround();
      if (s.landed && s.landed !== was.landed) {
        const { landed, project } = s;
        // The film doesn't show the change yet: whatever goes wrong here must not keep it from that.
        const show = (still: boolean, how?: { late: boolean; over: boolean }) => {
          try {
            const to = land(landed, project!, api.getState().frame, still, how);
            if (to !== undefined) void api.getState().openScene(to);
          } catch (e) {
            console.warn("Tomada: what an agent changed could not be shown", e);
            forgetAgentWork();
          }
        };
        if (!s.playing) return show(Date.now() >= looking && !dragging() && !document.querySelector(":active"));
        // Playing, the picture comes first.
        const before = ended;
        return whenIdle(() => !gone && api.getState().project?.id === project!.id && api.getState().replaced === s.replaced && show(false, { late: true, over: ended !== before }));
      }
      if (s.project && s.project.sequence !== was.project!.sequence && s.project.sequence !== s.landed?.to) end();
    });
    return () => {
      gone = true;
      stop();
      looking = 0;
      window.removeEventListener("input", typed, true);
      for (const e of events) window.removeEventListener(e, inTimeline, { capture: true });
    };
  }, [api]);
}
