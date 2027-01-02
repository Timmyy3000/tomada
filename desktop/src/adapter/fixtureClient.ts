import { DEFAULT_FRAME } from "../domain/properties";
import { applyEdit } from "../domain/edits";
import { effectProblem } from "../domain/effects";
import { clipName } from "../domain/clips";
import { apartProblem, chosenFor, formatOf, formatProblem, groupNameFor, makeProblem, makeScene, placeImports, takeSceneApart, type SceneImport, type SceneMaking } from "../domain/sceneEdits";
import { sceneFacts, soundRowFor, withScenes } from "../domain/scenes";
import { fileOf, filmOf, MAIN, nameFor, sceneId, sceneOf, titleOf, versionId, versionOf, type FilmVersion, type VersionNews } from "../domain/versions";
import { PERSON, type HistoryRow } from "../domain/history";
import type { Clip, Id, MediaAsset, Project, RecentProject } from "../domain/types";
import type { ProviderEvent, Reply } from "../../agent-host/events";
import type {
  AgentSendResult,
  Capability,
  CaptionSetup,
  EditResult,
  ExportProgress,
  ExportResult,
  ExportSettings,
  ImportResult,
  NewProject,
  ProjectFit,
  ProjectCopyResult,
  TomadaClient,
  TranscribeProgress,
  TranscribeResult,
  ReviewLook,
} from "./client";
import { sequenceDuration } from "../domain/edits";
import { isAudioTrack } from "../features/timeline/trackStyle";
import { demoAgent, demoProject, demoRecents, FPS } from "./fixtures";
import { kindOf, probeFile, rejectReason } from "./probe";

const DEMO_LANGUAGES = [
  { code: "en", label: "English" },
  { code: "es", label: "Spanish" },
  { code: "fr", label: "French" },
  { code: "de", label: "German" },
  { code: "pt", label: "Portuguese" },
];
const DEMO_MODEL_BYTES = 148_000_000;
// 18C's transcript: "poor" is the mishearing 18D corrects.
const DEMO_LINES = ["We started with a sketch.", "Then we made a sample.", "This is our first poor.", "Let it steep for a minute.", "Now taste the difference."];

/** Wait `ms`, or reject with an AbortError when `signal` fires first. */
function pause(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    let t: ReturnType<typeof setTimeout> | undefined;
    const stop = () => {
      clearTimeout(t);
      reject(new DOMException("Cancelled", "AbortError"));
    };
    if (signal?.aborted) return stop();
    t = setTimeout(() => {
      signal?.removeEventListener("abort", stop);
      resolve();
    }, ms);
    signal?.addEventListener("abort", stop, { once: true });
  });
}

let counter = 0;
const nextId = (prefix: string) => `${prefix}-${Date.now().toString(36)}-${(counter++).toString(36)}`;

/**
 * In-memory client used in the browser and in tests. It is honest about what it
 * is: nothing reaches disk, no model is contacted, and the UI labels it Demo.
 */
export class FixtureClient implements TomadaClient {
  readonly mode = "demo" as const;
  readonly defaultFolder = "~/Tomada";

  unsupported(cap: Capability): string | null {
    if ((cap === "addScene" || cap === "fitScene" || cap === "nameScene" || cap === "sceneSound" || cap === "makeScene" || cap === "apartScene" || cap === "importScenes") && !this.scenes) return "Demo mode has no scenes.";
    if (cap === "sharing") return "Demo mode sends nothing.";
    if (cap === "importPaths") return "Demo mode imports files chosen in the browser.";
    return null;
  }
  /** Review notes, for as long as the page is open. What lies in `answers` is what an agent said. */
  readonly reviews = new Map<Id, { text: string | null; turn: number; answers: Record<string, string>; pictures: Map<string, string> }>();
  private reviewOf(id: Id) {
    const file = fileOf(id);
    if (!this.reviews.has(file)) this.reviews.set(file, { text: null, turn: 0, answers: {}, pictures: new Map() });
    return this.reviews.get(file)!;
  }
  async reviewLook(id: Id, known: string | null, waiting: string[]): Promise<ReviewLook> {
    const r = this.reviewOf(id);
    const film = this.projects.get(fileOf(id))?.path ?? id;
    const stamp = r.text === null ? null : String(r.turn);
    return { film, folder: `${film}.review`, stamp, text: stamp === known ? null : r.text, answers: Object.fromEntries(waiting.filter((n) => n in r.answers).map((n) => [n, r.answers[n]!])) };
  }
  async reviewWrite(id: Id, base: string | null, text: string): Promise<string | null> {
    const r = this.reviewOf(id);
    if (base !== (r.text === null ? null : String(r.turn))) return null;
    Object.assign(r, { text, turn: r.turn + 1 });
    return String(r.turn);
  }
  async reviewPicture(id: Id, name: string, jpeg: Blob): Promise<void> {
    this.reviewOf(id).pictures.set(`stills/${name}`, URL.createObjectURL(jpeg));
  }
  reviewPictureUrl(id: Id, path: string): string {
    return this.reviewOf(id).pictures.get(path) ?? "";
  }
  /** Whether it can do scenes: only for a film given with `putFilm`, until the engine has them. */
  private scenes = false;
  /** Tests and pictures: a film with what its scenes hold. */
  putFilm(film: Project, inside: ReadonlyMap<Id, Project["sequence"]>) {
    this.scenes = true;
    this.projects.set(film.id, film);
    for (const [scene, sequence] of inside) this.projects.set(sceneId(film.id, scene), { ...film, id: sceneId(film.id, scene), sequence });
  }
  /** The film as it is seen from outside its scenes: how long each is now, and what stands for it in its clips. */
  private filmNow(id: Id): Project["sequence"] {
    const film = this.require(filmOf(id)).sequence;
    if (!film.scenes) return film;
    const scenes = film.scenes.map((s) => {
      const has = this.projects.get(sceneId(id, s.id))?.sequence;
      if (!has) return s;
      const sounds = new Set(has.tracks.filter(isAudioTrack).map((t) => t.id));
      return { ...s, uses: [...new Set([...has.clips.map((c) => c.assetId), ...(has.layers ?? []).flatMap((l) => l.shows ?? [])])], ...sceneFacts({ fps: has.fps, clips: has.clips.map((c) => ({ start: c.start, duration: c.duration, sound: sounds.has(c.trackId) })), layers: (has.layers ?? []).map((l) => ({ start: l.start, end: l.end, text: l.kind === "text" })) }) };
    });
    return withScenes(film, scenes);
  }
  /** The film after one of these, as the engine makes it; what is in a new scene is put down here. */
  private sceneMade(id: Id, film: Project["sequence"], op: SceneMaking): Project["sequence"] {
    const named = (c: Clip) => clipName(this.require(id).media, c, "A clip");
    const put = (scene: Id, sequence: Project["sequence"]) => void this.projects.set(sceneId(id, scene), { ...this.require(id), id: sceneId(id, scene), sequence });
    if (op.type === "makeScene") {
      const why = makeProblem(film, chosenFor(film, op.clipIds, op.group), named);
      if (why) throw new Error(why);
      const made = makeScene(film, op);
      put(op.id, made.inside);
      return made.film;
    }
    if (op.type === "apartScene") {
      const clip = film.clips.find((c) => c.id === op.clipId);
      const inside = clip?.scene && this.projects.get(sceneId(id, clip.scene.id));
      if (!clip || !inside) throw new Error("That scene isn’t in the film any more.");
      const why = apartProblem(film, clip);
      if (why) throw new Error(why);
      return takeSceneApart(film, clip, inside.sequence, groupNameFor(film, film.scenes!.find((s) => s.id === clip.scene!.id)!.name));
    }
    const all = op.scenes.map((s) => ({ s, from: this.at(s.file) }));
    const lost = all.find((x) => !x.from);
    if (lost) throw new Error(`${lost.s.name} couldn’t be read.`);
    const { film: made, problem } = placeImports(film, op, named);
    if (problem) throw new Error(problem);
    return all.reduce<Project["sequence"]>((now, { s, from }) => this.broughtIn(id, now, s, from!), made);
  }
  /** Another project's files and film put down here, and its sound beside its picture. */
  private broughtIn(id: Id, made: Project["sequence"], op: SceneImport, from: Project): Project["sequence"] {
    const project = this.require(id);
    project.media.push(...from.media.filter((m) => !project.media.some((x) => x.id === m.id)));
    this.projects.set(sceneId(id, op.id), { ...project, id: sceneId(id, op.id), sequence: structuredClone({ ...from.sequence, fps: made.fps, frame: made.frame }) });
    return op.sound ? applyEdit(made, { type: "sceneSound", clipId: op.clipId, track: soundRowFor(made, made.clips.find((c) => c.id === op.clipId)!) }, () => Number.MAX_SAFE_INTEGER) : made;
  }

  /** A project by where its file is. */
  private at(path: string): Project | undefined {
    return [...this.projects.values()].find((p) => p.path === path && sceneOf(p.id) === null);
  }

  async projectFits(id: Id, file: string): Promise<ProjectFit> {
    await pause(0);
    const [film, from] = [this.require(id).sequence, this.at(file)];
    const none = { seconds: 0, layers: 0, clips: 0, sounds: 0 };
    if (!from) return { ...none, why: "It couldn’t be read.", whyElse: "It couldn’t be read." };
    const { sequence: s } = from;
    const heard = new Set(s.tracks.filter(isAudioTrack).map((t) => t.id));
    const sounds = s.clips.filter((c) => heard.has(c.trackId)).length;
    const whyElse = s.scenes?.length ? "It has scenes of its own, and a scene can’t hold others yet." : sequenceDuration(s) === 0 ? "Nothing is in it yet." : null;
    const format = formatOf(s);
    return { seconds: sequenceDuration(s) / s.fps, layers: s.layers?.length ?? 0, clips: s.clips.length - sounds, sounds, format, why: formatProblem(format, formatOf(film), "this film") ?? whyElse, whyElse };
  }

  private recents: RecentProject[];
  private projects = new Map<Id, Project>();
  private history = new Map<Id, { past: Project["sequence"][]; future: Project["sequence"][] }>();
  /** The steps as the engine would list them, the newest last, how the film was after each, and what Undo and Redo do next. */
  private steps = new Map<Id, { rows: HistoryRow[]; states: Project["sequence"][]; done: number[]; undone: number[] }>();

  /** Demo transcription's step, in ms; tests make it short. */
  private tick: number;
  /** The demo speech model starts missing, so 18B's download shows; it stays once fetched. */
  private modelInstalled = false;

  /** A scripted agent turn, played for every request: screenshots and tests of the Agent panel. None: demo mode sends nothing. */
  private readonly agentTurn: ProviderEvent[] | null;
  private readonly agentWaits = new Map<string, (allow: boolean) => void>();
  private agentStopped: (() => void) | null = null;
  /** Demo exports run in the background, as the engine's do: editing goes on and Cancel stops them. */
  readonly backgroundExport: boolean = true;
  private exportTick: number;

  constructor(options: { empty?: boolean; transcribeTick?: number; modelInstalled?: boolean; agentTurn?: ProviderEvent[]; exportTick?: number } = {}) {
    this.tick = options.transcribeTick ?? 150;
    this.agentTurn = options.agentTurn ?? null;
    this.exportTick = options.exportTick ?? 300;
    this.modelInstalled = options.modelInstalled ?? false;
    this.recents = options.empty ? [] : demoRecents();
    const demo = demoProject();
    this.projects.set(demo.id, demo);
    const teaser = demoProject();
    teaser.id = "p-launch";
    teaser.name = "Launch teaser";
    teaser.path = "~/Tomada/Launch teaser.toma";
    this.projects.set(teaser.id, teaser);
  }

  async listRecents() {
    return [...this.recents].sort((a, b) => b.openedAt - a.openedAt);
  }

  async removeRecent(id: Id) {
    this.recents = this.recents.filter((r) => r.id !== id);
  }

  async restoreRecent(recent: RecentProject) {
    if (!this.recents.some((r) => r.id === recent.id)) this.recents.push(recent);
  }

  async createProject({ name, folder, settings }: NewProject) {
    const trimmed = name.trim();
    if (!trimmed) throw new Error("Enter a project name.");
    if (/[\\/:*?"<>|]/.test(trimmed)) throw new Error("Names can’t contain \\ / : * ? \" < > |");
    if (this.recents.some((r) => r.folder === folder && r.name.toLowerCase() === trimmed.toLowerCase())) {
      throw new Error("A project with this name is already in this folder.");
    }
    const project = this.blank(trimmed, folder);
    if (settings) project.sequence = applyEdit(project.sequence, { type: "settings", patch: settings }, () => 0);
    this.track(project, folder);
    // Never hand out the adapter's own object: later imports mutate it.
    return structuredClone(project);
  }

  async openProject(id: Id) {
    const recent = this.recents.find((r) => r.id === id);
    if (recent?.missing) throw new Error(`${recent.name}.toma isn’t at ${recent.folder} any more.`);
    const project = this.projects.get(id);
    if (!project) throw new Error("This project couldn’t be found.");
    if (recent) recent.openedAt = Date.now();
    if (sceneOf(id) !== null) return structuredClone({ ...project, media: this.require(filmOf(id)).media, film: this.filmNow(id) });
    return structuredClone({ ...project, sequence: this.filmNow(id) });
  }

  async createProjectFromFiles(files: File[]) {
    const media = files.filter((f) => kindOf(f) && !rejectReason(f));
    if (media.length === 0) {
      throw new Error(files.some((f) => /\.toma$/i.test(f.name)) ? "Open one project or choose media files." : "None of these files can be imported.");
    }
    const first = media[0]!;
    const stem = first.name.replace(/\.[^.]+$/, "");
    const folder = "~/Tomada";
    let name = stem;
    for (let n = 2; this.recents.some((r) => r.name === name && r.folder === folder); n++) name = `${stem} ${n}`;
    const project = this.blank(name, folder);
    this.projects.set(project.id, project);
    const result = await this.importFiles(project.id, files);
    // One video opens with a linked clip; several are placed by the store, as real files are.
    const videos = result.imported.filter((a) => a.kind === "video");
    if (files.length === 1 && videos.length === 1) {
      const v = videos[0]!;
      project.sequence = applyEdit(project.sequence, {
        type: "insert",
        id: nextId("c"),
        clip: { trackId: "t-v1", assetId: v.id, start: 0, sourceIn: 0, duration: v.duration, ...(v.hasAudio ? { linkId: "l-0" } : {}) },
      }, () => v.duration);
      if (v.hasAudio) {
        project.sequence = applyEdit(project.sequence, {
          type: "insert",
          id: nextId("c"),
          clip: { trackId: "t-a1", assetId: v.id, start: 0, sourceIn: 0, duration: v.duration, linkId: "l-0" },
        }, () => v.duration);
      }
    }
    this.track(project, folder, result.imported.find((a) => a.thumbnailUrl)?.thumbnailUrl);
    return { project: structuredClone(project), result };
  }

  async importFiles(projectId: Id, files: File[]): Promise<ImportResult> {
    // A file belongs to the film, also when it is brought into a scene.
    const project = this.require(filmOf(projectId));
    const imported: MediaAsset[] = [];
    const rejected: ImportResult["rejected"] = [];
    for (const file of files) {
      const reason = rejectReason(file);
      if (reason) {
        rejected.push({ name: file.name, reason });
        continue;
      }
      try {
        imported.push(await probeFile(file, project.sequence.fps, nextId("m")));
      } catch (e) {
        rejected.push({ name: file.name, reason: (e as Error).message });
      }
    }
    project.media.push(...imported);
    return structuredClone({ imported, rejected });
  }

  private readonly made = new Map<Id, FilmVersion[]>();
  private readonly versionEars = new Set<(id: Id, news: VersionNews) => void>();
  private versionsOf(id: Id): FilmVersion[] {
    const file = fileOf(id);
    let all = this.made.get(file);
    if (!all) this.made.set(file, (all = [{ name: MAIN, title: titleOf(MAIN), tip: 0, origin: 0 }]));
    return all;
  }
  versions(id: Id): FilmVersion[] {
    return this.versionsOf(id).map((v) => {
      const last = this.projects.has(versionId(id, v.name)) ? this.stepsOf(versionId(id, v.name)).rows.at(-1)! : undefined;
      return { ...v, ...(last && last.kind !== "create" ? { tip: last.id, at: last.at!, author: last.author ?? PERSON, ...(last.label ? { label: last.label } : {}) } : {}) };
    });
  }
  watchVersions(id: Id, heard: (news: VersionNews) => void) {
    const ear = (of: Id, news: VersionNews) => void (fileOf(of) === fileOf(id) && heard(news));
    this.versionEars.add(ear);
    return () => void this.versionEars.delete(ear);
  }
  async createVersion(id: Id, title: string, by?: Pick<FilmVersion, "author" | "at" | "label">) {
    const all = this.versionsOf(id);
    const version: FilmVersion = { name: nameFor(title, all.map((v) => v.name)), title, tip: 0, origin: 0, ...by };
    all.push(version);
    const to = versionId(id, version.name);
    this.projects.set(to, { ...structuredClone(this.require(id)), id: to });
    for (const hear of this.versionEars) hear(id, { version, what: "made", own: !by, author: by?.author ?? PERSON });
    return to;
  }
  async renameVersion(id: Id, title: string) {
    this.versionsOf(id).find((v) => v.name === versionOf(id))!.title = title;
  }
  async useVersion(id: Id, name: string) {
    const [project, from] = [this.require(id), this.require(versionId(id, name))];
    if (JSON.stringify(project.sequence) === JSON.stringify(from.sequence)) return null;
    this.historyOf(id).past.push(project.sequence);
    this.historyOf(id).future = [];
    const next = structuredClone(from.sequence);
    this.stepsOf(id).done.push(this.step(id, next, { kind: "edit", label: `Use “${this.versionsOf(id).find((v) => v.name === name)!.title}”` }));
    return this.show(id, next);
  }

  private stepsOf(id: Id) {
    let s = this.steps.get(id);
    if (!s) this.steps.set(id, (s = { rows: [{ id: 0, kind: "create", at: Date.now() }], states: [this.require(id).sequence], done: [], undone: [] }));
    return s;
  }
  private step(id: Id, state: Project["sequence"], row: Pick<HistoryRow, "kind" | "of" | "label">): number {
    const s = this.stepsOf(id);
    s.states.push(state);
    return s.rows.push({ id: s.rows.length, parent: s.rows.length - 1, author: PERSON, at: Date.now(), ...row }) - 1;
  }
  async historyPage(projectId: Id, before = Infinity) {
    const rows = this.stepsOf(projectId).rows.filter((r) => r.id < before).reverse().slice(0, 100);
    const last = rows.at(-1)?.id ?? 0;
    return structuredClone({ rows, ...(last > 0 ? { next: last } : {}) });
  }
  async goTo(projectId: Id, to: number) {
    const project = this.require(projectId);
    const s = this.stepsOf(projectId);
    // As the engine's client: Redo, when that makes just this one again.
    let again = s.undone.length ? s.rows[s.undone.at(-1)!]! : undefined;
    while (again && again.kind !== "edit") again = s.rows[again.of!];
    if (again?.id === to) return { ...(await this.redo(projectId))!, redone: true };
    const next = s.states[to]!;
    if (JSON.stringify(next) === JSON.stringify(project.sequence)) return null;
    const h = this.historyOf(projectId);
    h.past.push(project.sequence);
    h.future = [];
    s.done.push(this.step(projectId, next, { kind: "edit", of: to }));
    s.undone = [];
    return this.show(projectId, next);
  }

  async applyEdit(projectId: Id, op: Parameters<TomadaClient["applyEdit"]>[1], label?: string) {
    const project = this.require(projectId);
    // The demo refuses what the engine would (0.29 effect caps), with the same plain reason.
    if (op.type === "addEffect" || op.type === "updateEffect" || op.type === "removeEffect") {
      const why = effectProblem(project.sequence.clips.find((c) => c.id === op.clipId)?.effects ?? [], op);
      if (why) throw new Error(why);
    }
    const now = sceneOf(projectId) === null ? this.filmNow(projectId) : project.sequence;
    const durations = new Map([...this.require(filmOf(projectId)).media.map((m) => [m.id, m.duration] as const), ...now.clips.flatMap((c) => (c.scene?.asset ? [[c.assetId, c.scene.asset.duration] as const] : []))]);
    const next = op.type === "makeScene" || op.type === "apartScene" || op.type === "importScenes" ? this.sceneMade(projectId, now, op) : applyEdit(now, op, (id) => durations.get(id) ?? Number.MAX_SAFE_INTEGER);
    // An edit that changes nothing (a trim clamped to zero) is not a step to undo.
    if (JSON.stringify(next) === JSON.stringify(now)) return { ...this.result(projectId, project.sequence), changed: false };
    if (op.type === "addScene") this.projects.set(sceneId(projectId, op.id), { ...project, id: sceneId(projectId, op.id), sequence: { ...this.blank("", "").sequence, fps: next.fps, frame: next.frame } });
    const h = this.historyOf(projectId);
    const s = this.stepsOf(projectId);
    h.past.push(project.sequence);
    h.future = [];
    s.done.push(this.step(projectId, next, { kind: "edit", ...(label ? { label } : {}) }));
    s.undone = [];
    return this.show(projectId, next);
  }

  async historyState(projectId: Id) {
    const h = this.historyOf(projectId);
    return { canUndo: h.past.length > 0, canRedo: h.future.length > 0 };
  }

  private result(projectId: Id, sequence: Project["sequence"]): EditResult {
    const h = this.historyOf(projectId);
    return { sequence: structuredClone(sequence.scenes ? this.filmNow(projectId) : sequence), canUndo: h.past.length > 0, canRedo: h.future.length > 0 };
  }

  /** Show `next`: asset durations are frames, so a new rate recounts them and the result carries every asset. */
  private show(projectId: Id, next: Project["sequence"]): EditResult {
    const project = this.require(projectId);
    const from = project.sequence.fps;
    project.sequence = next;
    const r = this.result(projectId, next);
    if (next.fps === from) return r;
    // ponytail: rounds at each change, so odd lengths can drift a frame over many back-and-forth changes (demo only).
    project.media = project.media.map((m) => ({ ...m, duration: Math.round((m.duration * next.fps) / from) }));
    return { ...r, media: structuredClone(project.media) };
  }

  async undo(projectId: Id) {
    const project = this.require(projectId);
    const h = this.historyOf(projectId);
    const prev = h.past.pop();
    if (!prev) return null;
    h.future.push(project.sequence);
    const s = this.stepsOf(projectId);
    s.undone.push(this.step(projectId, prev, { kind: "undo", of: s.done.pop()! }));
    return this.show(projectId, prev);
  }

  async redo(projectId: Id) {
    const project = this.require(projectId);
    const h = this.historyOf(projectId);
    const next = h.future.pop();
    if (!next) return null;
    h.past.push(project.sequence);
    const s = this.stepsOf(projectId);
    s.done.push(this.step(projectId, next, { kind: "redo", of: s.undone.pop()! }));
    return this.show(projectId, next);
  }

  private historyOf(id: Id) {
    let h = this.history.get(id);
    if (!h) this.history.set(id, (h = { past: [], future: [] }));
    return h;
  }

  exportFolders() {
    return { video: ["Tomada", "exports"], project: ["Documents", "Tomada"] };
  }

  /**
   * Demo export (20): the progress of a real one on a timer, at the revision shown when it started. Nothing is
   * written, and the result says so.
   */
  async exportVideo(
    projectId: Id,
    { signal, onProgress, name, settings }: { signal?: AbortSignal; onProgress?: (p: ExportProgress) => void; name?: string; settings?: ExportSettings } = {},
  ): Promise<ExportResult> {
    const seq = this.require(projectId).sequence;
    if (!seq.clips.length) throw new Error("There’s nothing on the timeline to export yet.");
    const fileName = `${(name ?? this.require(projectId).name).replace(/\.mp4$/i, "")}.mp4`;
    const steps = 10;
    for (let i = 1; i <= steps; i++) {
      // Cancelled as the engine says it: nothing was written.
      await pause(this.exportTick, signal).catch(() => {
        throw Object.assign(new Error("Export cancelled. Nothing was saved."), { code: "cancelled" });
      });
      onProgress?.({ percent: (i / steps) * 100, stage: i < steps ? "drawing frames" : "finishing" });
    }
    const frames = sequenceDuration(seq);
    const fps = settings?.fps ?? seq.fps;
    return {
      path: `${this.defaultFolder}/exports/${fileName}`,
      fileName,
      relativePath: `exports/${fileName}`,
      frames: Math.round((frames / seq.fps) * fps),
      seconds: frames / seq.fps,
      width: settings?.width ?? seq.frame.width,
      height: settings?.height ?? seq.frame.height,
      elapsedMs: steps * this.exportTick,
      warnings: ["Demo mode writes no file."],
    };
  }

  /** Demo Editable project size: the walkthrough's originals, as if at 30 Mbps. */
  async projectCopySize(projectId: Id) {
    const p = this.require(projectId);
    const seconds = p.media.reduce((n, m) => n + m.duration / p.sequence.fps, 0);
    return Math.round(seconds * 3_750_000);
  }

  async exportProject(projectId: Id, folderName: string, { signal, onProgress }: { signal?: AbortSignal; onProgress?: (p: ExportProgress) => void } = {}): Promise<ProjectCopyResult> {
    const bytes = await this.projectCopySize(projectId);
    for (let i = 1; i <= 5; i++) {
      await pause(this.exportTick, signal);
      onProgress?.({ percent: i * 20, stage: i === 5 ? "done" : "copying media" });
    }
    return { path: `~/Documents/Tomada/${folderName}`, bytes };
  }

  async captionSetup(): Promise<CaptionSetup> {
    return { languages: DEMO_LANGUAGES, detect: true, model: { installed: this.modelInstalled, bytes: DEMO_MODEL_BYTES } };
  }

  async downloadCaptionModel({ onProgress, signal }: { onProgress?: (bytes: number) => void; signal?: AbortSignal }) {
    for (let got = 0; got < DEMO_MODEL_BYTES; ) {
      await pause(this.tick, signal);
      got = Math.min(DEMO_MODEL_BYTES, got + DEMO_MODEL_BYTES / 6);
      onProgress?.(Math.round(got));
    }
    this.modelInstalled = true;
  }

  /**
   * Demo transcription: the stages and progress of a real one, on a timer. Spoken tracks hear the walkthrough's
   * lines, spread over their clips as the timeline plays them; music hears no speech.
   */
  async transcribe(projectId: Id, { trackId }: { trackId: Id; language: string }, { onProgress, signal }: { onProgress?: (p: TranscribeProgress) => void; signal?: AbortSignal }): Promise<TranscribeResult> {
    const seq = this.require(projectId).sequence;
    const track = seq.tracks.find((t) => t.id === trackId);
    const spans = seq.clips.filter((c) => c.trackId === trackId && !c.text).map((c) => [c.start / seq.fps, (c.start + c.duration) / seq.fps] as const);
    if (!track || !isAudioTrack(track) || !spans.length) throw new Error("That track has no sound to transcribe.");
    const total = spans.reduce((n, [a, b]) => n + b - a, 0);
    onProgress?.({ phase: "preparing" });
    await pause(this.tick, signal);
    onProgress?.({ phase: "loading" });
    await pause(this.tick, signal);
    for (let done = 0; ; done = Math.min(total, done + total / 8)) {
      onProgress?.({ phase: "transcribing", processed: done, total });
      if (done >= total) break;
      await pause(this.tick, signal);
    }
    onProgress?.({ phase: "finalizing" });
    await pause(this.tick, signal);
    if (track.role === "music") return { noSpeech: true };
    // The lines share the spoken time evenly; each line's words share its time.
    const [from, to] = [spans[0]![0], spans[spans.length - 1]![1]];
    const step = (to - from) / DEMO_LINES.length;
    return {
      words: DEMO_LINES.flatMap((line, i) => {
        const words = line.split(" ");
        const start = from + i * step + 0.2;
        const each = (step - 0.6) / words.length;
        return words.map((text, j) => ({ text, start: start + j * each, end: start + (j + 1) * each }));
      }),
    };
  }

  async agentConnection() {
    return this.agentTurn ? { ...demoAgent(), status: "connected" as const } : demoAgent();
  }

  async sendAgentMessage(_p: Id, _c: Id, _m: unknown, _model: unknown, onEvent: (e: ProviderEvent) => void): Promise<AgentSendResult> {
    if (!this.agentTurn) return { delivered: false, reason: "Not sent. Demo mode has no agent connected. Connect Claude Code or Codex in Settings to send requests." };
    let stopped = false;
    let ended = false;
    const stop = new Promise<void>((resolve) => (this.agentStopped = () => ((stopped = true), resolve())));
    const turnId = "demo-turn";
    for (const e of this.agentTurn) {
      await Promise.race([pause(this.tick), stop]);
      if (stopped) break;
      onEvent(e);
      if (e.type === "turn.done") ended = true;
      if (e.type === "approval.needed") {
        const allowed = await Promise.race([new Promise<boolean>((resolve) => this.agentWaits.set(e.approvalId, resolve)), stop.then(() => false)]);
        if (!allowed && !stopped) {
          onEvent({ type: "text.delta", turnId, text: " Left it as it is." });
          break;
        }
      }
    }
    if (!ended) onEvent({ type: "turn.done", turnId, status: stopped ? "interrupted" : "completed" });
    this.agentStopped = null;
    return { delivered: true };
  }

  approveAgent(_chatId: Id, approvalId: string, reply: Reply): void {
    this.agentWaits.get(approvalId)?.(reply !== "no");
    this.agentWaits.delete(approvalId);
  }

  stopAgent(_chatId?: Id): void {
    this.agentStopped?.();
  }

  private blank(name: string, folder: string): Project {
    return {
      id: nextId("p"),
      name,
      path: `${folder}/${name}.toma`,
      modifiedAt: Date.now(),
      media: [],
      folders: [],
      sequence: {
        fps: FPS,
        frame: { ...DEFAULT_FRAME },
        tracks: [
          { id: "t-v1", ref: "V1", role: "video", initialRole: "video", hidden: false, muted: false, locked: false, soloed: false, color: null },
          { id: "t-a1", ref: "A1", role: "audio", initialRole: "audio", hidden: false, muted: false, locked: false, soloed: false, color: null },
        ],
        clips: [],
      },
    };
  }

  private track(project: Project, folder: string, thumbnailUrl?: string) {
    this.projects.set(project.id, project);
    const now = Date.now();
    this.recents.push({
      id: project.id,
      name: project.name,
      folder,
      path: project.path,
      modifiedAt: now,
      openedAt: now,
      duration: 0,
      fps: project.sequence.fps,
      missing: false,
      ...(thumbnailUrl ? { thumbnailUrl } : {}),
    });
  }

  private require(id: Id): Project {
    const p = this.projects.get(id);
    if (!p) throw new Error("Project is not open.");
    return p;
  }
}
