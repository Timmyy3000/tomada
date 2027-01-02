import { create } from "zustand";
import type { StoreApi } from "zustand";
import { sequenceDuration } from "../../domain/edits";
import { answerName, changed, forAgent, listed, MOST_TEXT, parseReview, placeOf, settledBy, tickedNow, whereNow, type Change, type Place, type ReviewFile, type ReviewNote, type Shape, type ShapeColor, type ShapeKind } from "../../domain/review";
import type { Frames, Id, Project } from "../../domain/types";
import { fileOf, MAIN, sceneOf, versionOf } from "../../domain/versions";
import type { EditorStore } from "../../state/store";
import { drawnPicture, jpegOf } from "./pictures";

type Api = StoreApi<EditorStore>;

/** What is being written or drawn: a new note, one that is changed, or the comment of one that is opened again. */
export interface Draft {
  for: "new" | "edit" | "reopen";
  id: string;
  frame: Frames;
  end: number | null;
  text: string;
  shapes: Shape[];
  /** Of a new one: what it keeps of its place in the film. */
  place?: ReturnType<typeof placeOf>;
  version?: string;
  /** The film was playing, and goes on once this is saved. */
  resume: boolean;
  /** The last thing done was a line: Ctrl+Z takes it back, and not what was typed. */
  drewLast: boolean;
}

interface ReviewState {
  on: boolean;
  /** The project file the notes are of. */
  film: Id | null;
  status: "looking" | "ready" | "newer" | "unreadable";
  /** Why the notes can't be read or saved now. What is written stays here meanwhile. */
  why: string | null;
  /** As on the disk, with what isn't there yet. */
  file: ReviewFile | null;
  folder: string;
  path: string;
  draft: Draft | null;
  tool: ShapeKind;
  color: ShapeColor;
  keepPlaying: boolean;
  selected: string | null;
  hideDone: boolean;
  /** Past reviews are shown in the list's place. */
  past: boolean;
  /** Just finished, and so many open notes were copied; `copied` is false when the clipboard said no. */
  told: { open: number; copied: boolean } | null;
  removed: ReviewNote | null;
  tab: "notes" | "chat";
}

const fresh = { film: null, status: "looking" as const, why: null, file: null, folder: "", path: "", draft: null, selected: null, past: false, told: null, removed: null };
export const useReview = create<ReviewState>()(() => ({ on: false, tool: "pen", color: "red", keepPlaying: false, hideDone: false, tab: "notes", ...fresh }));
const { getState: get, setState: set } = useReview;

const LOOK_MS = 3000;
const KEY = "tomada.review:";

/** What is on the disk, its stamp, and what isn't there yet, in the order it was done. */
let disk: ReviewFile | null = null;
let stamp: string | null = null;
let pending: Change[] = [];

/* ---- kept through a crash: what isn't on the disk yet, and the sentence being typed ---- */

function keep() {
  const { film, draft } = get();
  if (!film) return;
  try {
    if (pending.length || draft) localStorage.setItem(KEY + film, JSON.stringify({ pending, draft }));
    else localStorage.removeItem(KEY + film);
  } catch {
    // No storage: then it lasts as long as the window.
  }
}
function kept(film: Id): { pending: Change[]; draft: Draft | null } {
  try {
    const v = JSON.parse(localStorage.getItem(KEY + film) ?? "null") as { pending?: Change[]; draft?: Draft | null } | null;
    return { pending: Array.isArray(v?.pending) ? v.pending : [], draft: v?.draft ? { ...v.draft, resume: false } : null };
  } catch {
    return { pending: [], draft: null };
  }
}

const shown = () => set({ file: disk && pending.reduce(changed, disk) });
function change(api: Api, ...changes: Change[]) {
  pending.push(...changes);
  shown();
  keep();
  void sync(api);
}

/* ---- the file ---- */

let turn: Promise<void> = Promise.resolve();
/** Reads what others wrote, takes in what agents answered, and writes what was done here. One at a time. */
export function sync(api: Api): Promise<void> {
  const next = turn.then(() => once(api)).catch((e: unknown) => set({ why: e instanceof Error ? e.message : String(e) }));
  turn = next;
  return next;
}
async function once(api: Api): Promise<void> {
  const { client } = api.getState();
  const film = get().film;
  if (!film || !client.reviewLook || !client.reviewWrite) return;
  // Somebody else wrote in between: once more, on what is there now.
  for (let i = 0; i < 20; i++) {
    const waiting = () => (disk ? pending.reduce(changed, disk).notes.filter((n) => n.state === "open" && n.id !== get().draft?.id).map(answerName) : []);
    const asked = waiting();
    let look = await client.reviewLook(film, disk && stamp, asked);
    if (get().film !== film) return;
    if (look.text !== null || !disk || look.stamp !== stamp) {
      const name = api.getState().project?.name ?? "";
      const seq = api.getState().project?.sequence;
      const parsed = parseReview(look.text, { file: look.film.split(/[\\/]/).pop(), name, ...(seq ? { width: seq.frame.width, height: seq.frame.height, fps: seq.fps } : {}) });
      if (parsed.kind !== "ready") return set({ status: parsed.kind, file: null, folder: look.folder, path: look.film });
      [disk, stamp] = [parsed.file, look.stamp];
      // There are notes to wait for that weren't asked about.
      if (waiting().some((n) => !asked.includes(n))) look = { ...look, answers: (await client.reviewLook(film, stamp, waiting())).answers };
      if (get().film !== film) return;
    }
    const mine = pending.length;
    const own = pending.reduce(changed, disk);
    const next = settledBy(own, look.answers, new Date().toISOString()).reduce(changed, own);
    set({ status: "ready", folder: look.folder, path: look.film });
    if (next === disk) {
      pending.splice(0, mine);
      break;
    }
    const to = await client.reviewWrite(film, stamp, `${JSON.stringify(next.raw, null, 2)}\n`);
    if (get().film !== film) return;
    if (to === null) continue;
    [disk, stamp] = [next, to];
    pending.splice(0, mine);
    break;
  }
  set({ why: null });
  shown();
  keep();
  void makePictures(api);
}

/** The notes of the film that is open. Resolves to how to stop looking after them. */
export function follow(api: Api, project: Id): () => void {
  const film = fileOf(project);
  [disk, stamp, pending] = [null, null, []];
  const was = kept(film);
  pending = was.pending;
  set({ ...fresh, film, draft: was.draft });
  void sync(api);
  const look = () => void (document.visibilityState === "visible" && sync(api));
  const timer = setInterval(() => get().on && look(), LOOK_MS);
  window.addEventListener("focus", look);
  return () => {
    clearInterval(timer);
    window.removeEventListener("focus", look);
    if (get().film === film) set({ ...fresh, on: false });
  };
}

/* ---- pictures ---- */

let making = false;
/** The pictures that are missing, one after another and never while the film plays: making one takes the engine from it. */
async function makePictures(api: Api): Promise<void> {
  if (making) return;
  making = true;
  try {
    for (const tried = new Set<string>(); ; ) {
      const { client, project, playing } = api.getState();
      const { file, film } = get();
      const n = file?.notes.find((x) => !tried.has(x.id) && (!x.still || (x.shapes.length > 0 && !x.still_drawn)) && (x.version ?? MAIN) === (project && versionOf(project.id)));
      const engine = project && sceneOf(project.id) === null && fileOf(project.id) === film ? client.enginePicture?.(project.id) : null;
      if (!n || !engine || !project || playing || !client.reviewPicture || !client.reviewPictureUrl) return;
      tried.add(n.id);
      const place = whereNow(n, project.sequence, project.media, sequenceDuration(project.sequence));
      if (!n.still && place.state !== "here") continue;
      try {
        const url = n.still ? client.reviewPictureUrl(project.id, n.still) : await engine.frame(place.frame, `review-${n.id}`, new AbortController().signal);
        const blob = await fetch(url).then((r) => r.blob());
        const set: Extract<Change, { do: "edit" }>["set"] = {};
        if (!n.still) {
          await client.reviewPicture(project.id, `${n.id}.jpg`, await jpegOf(blob));
          set.still = `stills/${n.id}.jpg`;
        }
        if (n.shapes.length) {
          // A name of its own each time: the page keeps the picture of one it has shown.
          const name = `${n.id}-drawn${n.still ? `-${Date.now().toString(36)}` : ""}.jpg`;
          await client.reviewPicture(project.id, name, await drawnPicture(blob, n.shapes));
          set.still_drawn = `stills/${name}`;
        }
        if (get().film !== film) return;
        change(api, { do: "edit", id: n.id, set });
      } catch (e) {
        // Without its picture a note is still a note; it is tried again with the next look.
        console.warn("Tomada: no picture of a review note:", e);
      }
    }
  } finally {
    making = false;
  }
}

/* ---- where they are ---- */

const placed = new WeakMap<ReviewFile, { seq: Project["sequence"]; media: Project["media"]; places: Map<string, Place> }>();
/** Where each note is in the film as it is shown. */
export function placesOf(file: ReviewFile, { sequence: seq, media }: Project): ReadonlyMap<string, Place> {
  const known = placed.get(file);
  if (known?.seq === seq && known.media === media) return known.places;
  const total = sequenceDuration(seq);
  const places = new Map(file.notes.map((n) => [n.id, whereNow(n, seq, media, total)]));
  placed.set(file, { seq, media, places });
  return places;
}
const placeNow = (api: Api, id: string) => {
  const { project } = api.getState();
  const { file } = get();
  return project && file ? placesOf(file, project).get(id) : undefined;
};
const noteBy = (id: string | null) => get().file?.notes.find((n) => n.id === id);

/* ---- what a person does ---- */

export async function enterReview(api: Api): Promise<void> {
  const s = api.getState();
  if (get().on || !s.project || !s.client.reviewLook) return;
  if (s.picking) return s.notify("Finish or cancel picking for the chat first.");
  // A review is of the whole film: out of a scene, at the same picture. That also saves what is typed.
  if (sceneOf(s.project.id) !== null) await s.openScene(null);
  else {
    const unsaved = await s.settle();
    if (unsaved) return s.notify(unsaved);
  }
  if (api.getState().project && sceneOf(api.getState().project!.id) !== null) return;
  api.getState().setExpanded(false);
  if (api.getState().playTarget === "source") api.getState().backToTimeline();
  set({ on: true, past: false, told: null, selected: null, tab: "notes" });
  void sync(api);
}
export const leaveReview = () => set({ on: false, told: null, removed: null, past: false });

const newId = () => `n-${[...crypto.getRandomValues(new Uint8Array(4))].map((b) => b.toString(16).padStart(2, "0")).join("")}`;
/** A note starts at the picture on screen, or at `frame` when that was before. The film stops there, unless it is to go on. */
export function begin(api: Api, frame?: Frames, wasPlaying = api.getState().playing): void {
  const { project } = api.getState();
  if (get().draft || !project || get().status !== "ready") return;
  const at = frame ?? api.getState().frame;
  const version = versionOf(project.id);
  const goesOn = get().keepPlaying;
  if (!goesOn) {
    api.getState().setPlaying(false);
    if (api.getState().frame !== at) api.getState().seek(at);
  }
  set({
    draft: { for: "new", id: newId(), frame: at, end: null, text: "", shapes: [], place: placeOf(project.sequence, project.media, at), ...(version === MAIN ? {} : { version }), resume: wasPlaying && !goesOn, drewLast: false },
    selected: null,
    told: null,
    removed: null,
    past: false,
    tab: "notes",
  });
}
const redraft = (patch: Partial<Draft>) => {
  const { draft } = get();
  if (!draft) return;
  set({ draft: { ...draft, ...patch } });
  keep();
};
export function write(api: Api, text: string): void {
  if (!get().draft) {
    if (!text.trim()) return;
    begin(api);
  }
  redraft({ text: text.slice(0, MOST_TEXT), drewLast: false });
}
export const draw = (shape: Shape) => get().draft && redraft({ shapes: [...get().draft!.shapes, shape], drewLast: true });
/** Takes the last line back. False when there is none, or something was typed since. */
export function undoLine(): boolean {
  const { draft } = get();
  if (!draft?.shapes.length || (!draft.drewLast && draft.text)) return false;
  redraft({ shapes: draft.shapes.slice(0, -1) });
  return true;
}
export function discard(api: Api): void {
  const { draft } = get();
  set({ draft: null });
  keep();
  if (draft?.resume) api.getState().setPlaying(true);
}
export function save(api: Api): void {
  const { draft } = get();
  if (!draft) return;
  const text = draft.text.trim();
  const at = new Date().toISOString();
  set({ draft: null });
  if (draft.for === "reopen") {
    const n = noteBy(draft.id);
    if (n) change(api, { do: "reopen", id: n.id, opening: n.opening, at, text });
    set({ selected: draft.id, past: false });
  } else if (!text && !draft.shapes.length) keep();
  else if (draft.for === "edit") {
    const was = noteBy(draft.id);
    const redrawn = JSON.stringify(was?.shapes) !== JSON.stringify(draft.shapes);
    change(api, { do: "edit", id: draft.id, set: { text, ...(redrawn ? { shapes: draft.shapes, still_drawn: null } : {}) } });
  } else {
    const { place, version } = draft;
    const review = (get().file?.reviews.length ?? 0) + 1;
    change(api, { do: "add", note: { id: draft.id, opening: 1, state: "open", review, written: at, text, ...(version ? { version } : {}), ...place!, film_end_seconds: draft.end, shapes: draft.shapes, still: null, still_drawn: null, comments: [], settled: [] } });
  }
  if (draft.resume) api.getState().setPlaying(true);
}

/** Shows a note: the film goes to its place. */
export function select(api: Api, id: string | null): void {
  const place = id ? placeNow(api, id) : undefined;
  api.getState().setPlaying(false);
  if (place) api.getState().seek(place.frame);
  set({ selected: id, told: null });
}
/** The note before or after the playhead's, in the list as it is shown. */
export function selectNext(api: Api, by: 1 | -1): void {
  const notes = inList();
  const at = notes.findIndex((n) => n.id === get().selected);
  const frame = api.getState().frame;
  const to = at >= 0 ? at + by : by > 0 ? notes.findIndex((n) => (placeNow(api, n.id)?.frame ?? 0) >= frame) : notes.findLastIndex((n) => (placeNow(api, n.id)?.frame ?? 0) <= frame);
  if (notes[to]) select(api, notes[to].id);
}
export const inList = (): ReviewNote[] => {
  const { file, hideDone } = get();
  return file ? listed(file).filter((n) => !hideDone || n.state === "open") : [];
};
export function edit(api: Api, id: string): void {
  const n = noteBy(id);
  if (!n || get().draft) return;
  select(api, id);
  set({ draft: { for: "edit", id, frame: api.getState().frame, end: n.film_end_seconds, text: n.text, shapes: n.shapes, resume: false, drewLast: false } });
  keep();
}
/** The comment on why it is opened again; with Enter it is open. */
export function reopen(api: Api, id: string): void {
  const n = noteBy(id);
  if (!n || get().draft) return;
  select(api, id);
  set({ draft: { for: "reopen", id, frame: api.getState().frame, end: null, text: "", shapes: n.shapes, resume: false, drewLast: false } });
  keep();
}
export function remove(api: Api, id: string): void {
  const n = noteBy(id);
  if (!n || get().draft?.id === id) return;
  set({ removed: n, selected: null });
  change(api, { do: "remove", id });
}
export function unremove(api: Api): void {
  const { removed } = get();
  set({ removed: null });
  if (removed) change(api, { do: "add", note: removed });
}
export function tick(api: Api, id: string): void {
  const { file } = get();
  const n = noteBy(id);
  if (!n || !file || get().draft?.id === id) return;
  const at = new Date().toISOString();
  if (n.state === "open") change(api, { do: "settle", id, opening: n.opening, by: "person", at });
  else if (tickedNow(file, n)) change(api, { do: "reopen", id, opening: n.opening, at, text: "" });
}
/** A note over a stretch of the film, up to `frame`; back before its start it is a moment again. */
export function stretch(api: Api, id: string, frame: Frames): void {
  const n = noteBy(id);
  const [place, project] = [placeNow(api, id), api.getState().project];
  if (!n || !place || !project) return;
  const long = frame - place.frame;
  change(api, { do: "edit", id, set: { film_end_seconds: long < 1 ? null : Math.round((n.film_seconds + long / project.sequence.fps) * 1000) / 1000 } });
}

/** To the editor at a note's moment, with its shot selected. */
export function editShot(api: Api, id: string): void {
  const place = placeNow(api, id);
  if (!place?.clip) return;
  const s = api.getState();
  s.setPlaying(false);
  s.seek(place.frame);
  s.selectClips([place.clip]);
  leaveReview();
  s.revealSelection();
}

async function copy(api: Api): Promise<boolean> {
  const { project } = api.getState();
  const { file, folder, path } = get();
  if (!project || !file) return false;
  const notes = file.notes.filter((n) => n.state === "open");
  try {
    await navigator.clipboard.writeText(forAgent({ name: project.name, path, folder, notes, fps: project.sequence.fps, places: placesOf(file, project) }));
    return true;
  } catch {
    return false;
  }
}
/** Closes this review, and copies what is open for an agent. */
export async function finish(api: Api): Promise<void> {
  if (get().draft) save(api);
  api.getState().setPlaying(false);
  change(api, { do: "finish", at: new Date().toISOString() });
  // For the pictures' names. The clipboard waits for a click no longer than a few seconds.
  await Promise.race([sync(api).then(() => makePictures(api)), new Promise((r) => setTimeout(r, 2000))]);
  const copied = await copy(api);
  set({ told: { open: get().file?.notes.filter((n) => n.state === "open").length ?? 0, copied }, selected: null, past: false });
}
export const copyAgain = async (api: Api) => set({ told: { open: get().told?.open ?? 0, copied: await copy(api) } });
