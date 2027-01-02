import { dissolveAt } from "../../domain/transitions";
import { stackOf } from "./frameStack";
import { rowName, type HistoryPage, type HistoryRow } from "../../domain/history";
import { fileOf, filmOf, MAIN, nameFor, sceneOf, titleOf, versionId, versionOf, type FilmVersion, type VersionNews } from "../../domain/versions";
import { batchId, filmAt, inOneScene, nextRedo, PERSON, stepsOf, type Lost, type Row, type Step, type Steps } from "./steps";
import type { EditOp } from "../../domain/edits";
import type { BroughtStep } from "../client";
import { note } from "../host/note";
import { hash as nameOf } from "../../domain/hash";
import { PreviewStore, type PreviewFolder } from "./previewStore";
import { pinOf, PreviewAudio, type PreviewPin } from "./previewAudio";
import { sequenceDuration } from "../../domain/edits";
import { markParts } from "../../domain/parts";
import { LONGEST_CALL_MS, type ProviderEvent } from "../../../agent-host/events";
import type { AgentConnection, ChatMessage, Frames, Id, MediaAsset, Project, RecentProject, Sequence } from "../../domain/types";
import type { AgentSendResult, Capability, EditResult, ExportQuality, ExportResult, ImportResult, ExportProgress, FootageLeft, LackingOriginal, NewProject, ProjectCopyResult, ProjectFit, TomadaClient, FramePart, FrameParts } from "../client";
import { CAPTION_FONT, CAPTION_LOOK, CLIP_GROUPS, CLIP_SPEED, exportOutsideRoot, factsOf, graphicsEnd, pictureEnd, HELD_KEYS, LAYER_STATE, LINKS, layerGroupsOf, layersOf, mediaInLayers, mergeLocal, momentsOf, trackMovesIn, parseTrackId, type TrackRef, newPlan, removeTrackUnsupported, storedSolos, toEngineOps, toMediaAsset, toSequence, trackMoves, UNSUPPORTED_EDITS, withLocalTracks, type LocalTrack } from "./mapping";
import { EngineError, McpClient, type CallOptions, type Progress, type ServerInfo } from "./mcp";
import { basename, dirname, isAbsolute, joinRoot, mediaPath, normalize, outsideWorkspace, relativeTo, stripVerbatim } from "./paths";
import { parseTime, toNumber, type Rational, framesToTime } from "./time";
import { madeSeconds } from "../../domain/clips";
import { enginePeaks } from "../peakSource";
import type { Peaks } from "../../features/media/peaks";
import type { LineTransport } from "./transport";
import type { FeedbackSent, Sharing } from "../../domain/sharing";
import type { BranchNotice, EngineBranch, EngineClip, EngineCommit, EngineFit, EngineFootage, EngineGraph, EngineLayerGroup, EngineMedia, EngineMoment, EngineOp, EnginePeaks, EngineProjectExport, EngineRangeRender, EngineRedo, EngineSequence, EngineStatus, EngineTelemetry, EngineTimeline, EngineUndo, MediaNotice, RevisionNotice, TimelineDiff } from "./wire";
import { formatOf, formatProblem, type FilmFormat } from "../../domain/sceneEdits";
import { hash } from "../../domain/hash";
import { sceneAsset, sceneIn, withScenes, type FilmPlace } from "../../domain/scenes";
import { compareVersions, EXPECTED_ENGINE_CONTRACT, parseVersion } from "../host/engineVersion";

/** The only engine contract this client speaks. */
/** The contract this app speaks: the one in engine-pin.json, so the pin is the only place to change it. */
export const ENGINE_CONTRACT: string = EXPECTED_ENGINE_CONTRACT;

/**
 * What the engine tells whoever made an edit that they may not have meant (0.49.0, src/notes.rs and src/bare.rs): in ids and pixels, for
 * someone who doesn't see the film. The person does, and nothing was changed besides, which is what Details lists.
 */
const FOR_AGENTS = /^(this was main, and |layer "|the sound of clip "|clip ".*" does not fill the frame )/;

/** Exports go in this folder of the workspace. */
export const EXPORTS_DIR = "exports";

/** A file name stem safe on every desktop OS: no folders, no illegal characters, no reserved Windows name. "" if none is left. */
function safeStem(name: string): string {
  const stem = basename(name)
    .replace(/[<>:"/\\|?*\u0000-\u001f]/g, "_")
    .replace(/[. ]+$/, "")
    .trim();
  // Windows treats a device name with any extension as the device: CON, CON.final, aux.cut.
  return /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)/i.test(stem) ? `_${stem}` : stem;
}

/** "cuts/First cut.toma" -> "First cut.mp4", safe on every desktop OS. */
export function exportFileName(id: Id): string {
  const projectId = fileOf(id);
  return `${safeStem(basename(projectId).replace(/\.toma$/i, "")) || "Export"}.mp4`;
}

/** The file an export is written as (20): the typed name made safe, or the project's when nothing usable is typed. */
export function exportFileNameFor(projectId: Id, name?: string): string {
  const stem = name ? safeStem(name.trim().replace(/\.mp4$/i, "")) : "";
  return stem ? `${stem}.mp4` : exportFileName(projectId);
}

/**
 * The originals project_export's not_found names, each as `media "a.mp4" (sha256 <hash>)`: missing, or changed since
 * it was imported ("… has changed since it was imported (…); media "a.mp4" (sha256 <hash>) is needed").
 */
export function lackingOriginals(message: string): LackingOriginal[] {
  const out = new Map<string, boolean>();
  for (const m of message.matchAll(/(has changed since it was imported \([^)]*\); )?media "(?:[^"\\]|\\.)*" \(sha256 ([0-9a-f]{64})\)/g)) out.set(m[2]!, !!m[1]);
  return [...out].map(([assetId, changed]) => ({ assetId, changed }));
}

/** New projects: 1920×1080 at 30 fps unless the UI asks otherwise (it can't yet). */
export const NEW_PROJECT = { width: 1920, height: 1080, frameRate: 30 } as const;

/**
 * What the host says about one media file outside the root: not answered yet, not allowed, never to be allowed (it is no
 * file on a disk or a share), or allowed and there, not there, or still being looked for.
 */
export interface OutsideMedia {
  state: "ask" | "refused" | "blocked" | "looking" | "ready" | "missing";
  /** Looking at it contacts another computer. */
  network: boolean;
}

export interface EngineClientOptions {
  /** Milliseconds; injectable for tests. */
  now?: () => number;
  /** Unique ids for edit batch_ids. */
  newId?: () => string;
  /** The size of a linked media file on disk (absolute path), or only whether it is there. Without it, media isn't checked. */
  mediaPresent?: (absolutePath: string) => Promise<number | boolean>;
  /**
   * What the user has said about media `project` (absolute) lists outside the root, one answer per path; the host opens
   * the allowed ones to the viewer. Nothing else may look at such a path before that: a look can contact a server.
   */
  outsideMedia?: (project: string, paths: string[]) => Promise<OutsideMedia[]>;
  /** Remember the user's answer for those paths. Resolves to why it holds only for this run, or null. */
  answerOutsideMedia?: (project: string, paths: string[], allow: boolean) => Promise<string | null>;
  /** Host mapping from an absolute media path to a URL the webview can play. */
  mediaUrl?: (absolutePath: string) => string | undefined;
  timeoutMs?: number;
  /**
   * Start another engine on the same root (same binary, --no-app) for one export. The engine answers one call at a
   * time, so an export in this client's engine would hold every edit until it ends; in its own, edits go on. Its
   * close() must stop it at once (a render reads no input). Without it, exports run in this client's engine.
   */
  exportEngine?: (forAgent?: boolean) => Promise<LineTransport>;
  /** How long a cancelled export engine gets to stop by itself before it is stopped by force. Default 2 s. */
  cancelGraceMs?: number;
  /** Delete what a stopped export engine left beside `output` (relative to the root): its .<name>.<pid>-<n>.tmp files. */
  removeExportScraps?: (output: string) => Promise<void>;
  /** The folder for preview pictures, made and relative to the root, and what is in it. With exportEngine: enginePicture. */
  previewFolder?: () => Promise<PreviewFolder>;
}

/** The first contract whose layers have a time and keyframes of their own. */
const LAYERS_SINCE = "0.38.0";
/** The first whose every build stores hide and lock, of tracks and of layers. */
const STATE_SINCE = "0.44.0";

/** One thing of a frame, topmost first (layer_inspect without a layer). */
interface EngineItemBox {
  layer?: string;
  clip?: string;
  bounds: Rect;
  corners: [number, number][];
}

interface Rect {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

interface Open {
  /** The project's id here: the file, and which version of the film (domain/versions.ts). */
  id: Id;
  /** The file, from the root: `project` in every call to the engine. */
  rel: string;
  /** The version, as the engine names it. */
  branch: string;
  head: number;
  /** The engine's hash of the state at `head`; empty when it came by a notice. */
  hash: string;
  fps: Rational;
  seq: Sequence;
  clips: Map<string, EngineClip>;
  media: Map<string, EngineMedia>;
  storedSolo: Set<Id>;
  /** This version's undo and redo state, as the engine reports it. */
  history: History;
  /** Paths outside the root that the host has looked at on the user's word. Any other there is held (`held`). */
  opened: Set<string>;
  /** The engine's timeline and canvas at `head`, which a timeline_diff is applied to. */
  timeline: EngineTimeline;
  canvas: { width: number; height: number };
  /** The rest of the engine's state at `head` (layers, background, whatever else it reports), for enginePicture. */
  state: Record<string, unknown>;
  /** What of it is a graph, as the engine works it out. */
  graphs?: readonly EngineGraph[] | undefined;
  /** The ids of its text and graphics. */
  layers: Id[];
  /** The display name (0.24 set_project_name), when one is set. */
  name?: string | undefined;
  /** This client's track moves, by the revision that committed each: their undo and redo move held settings exactly. */
  trackMoves: Map<number, Map<Id, Id>>;
}

/** Which version a call is for. Nothing for main: the engine takes that for granted. */
const onBranch = (id: Id): { branch?: string } => (versionOf(id) === MAIN ? {} : { branch: versionOf(id) });
/** Which scene of the film a call is for. Nothing for the film itself. */
const inScene = (id: Id): { sequence?: string } => (sceneOf(id) === null ? {} : { sequence: sceneOf(id)! });

/** The engine's answer about a film, as it is for `id`: one of its scenes has the film's size and rates, and all else of its own. */
function seenFrom(id: Id, status: EngineStatus): EngineStatus {
  const { sequences = [], ...film } = status.state;
  const of = sceneOf(id) ?? undefined;
  const graphs = status.graphs?.filter((g) => g.sequence === of);
  const own = graphs ? { graphs } : {};
  if (of === undefined) return { ...status, state: { ...film, ...(sequences.length ? { sequences } : {}) }, ...own };
  const s = sequences.find((x) => x.id === of);
  if (!s || !film.timeline) throw new EngineError("not_found", "This scene isn’t in the film any more.");
  const { id: _id, name: _name, layers, layer_groups, moments, clips = [], ...rest } = s;
  const timeline: EngineTimeline = { frame_rate: film.timeline.frame_rate, audio_rate: film.timeline.audio_rate, clips, ...rest };
  return { ...status, state: { canvas: film.canvas, ...(film.name === undefined ? {} : { name: film.name }), ...(layers ? { layers } : {}), ...(layer_groups ? { layer_groups } : {}), ...(moments ? { moments } : {}), timeline }, ...own };
}

/**
 * Why a project can't be a scene of a film, for a person; null when it can. The engine's own reason is for agents, and
 * stands only for what this doesn't know. `whyElse`: for a film with its size and rates. The engine says one reason at a
 * time, so with another size what else is wrong can come out at the edit alone.
 */
export function whyNot(r: EngineFit, film: FilmFormat): Pick<ProjectFit, "format" | "why" | "whyElse"> {
  const both = (why: string | null) => ({ why, whyElse: why });
  if (r.frame_rate === undefined) return both("It is a still picture, and a scene has to run.");
  const format: FilmFormat = { width: r.width, height: r.height, rate: String(r.frame_rate), audioRate: r.audio_rate ?? 48000 };
  if (r.why === undefined) return { format, ...both(null) };
  const { missing } = r;
  // Whether all that is chosen fits beside the film is the window's to say.
  if (/^its footage takes /.test(r.why)) return { format, ...both(formatProblem(format, film, "this film")), whyElse: null };
  const lacks = !missing.length ? null : missing.length === 1 ? `${missing[0]} in it can’t be read from here.` : `${missing.length} files in it can’t be read from here: ${missing.slice(0, 2).join(", ")}${missing.length > 2 ? " …" : ""}.`;
  const other = formatProblem(format, film, "this film");
  if (other) return { format, why: other, whyElse: lacks };
  if (/scenes? of its own/.test(r.why)) return { format, ...both("It has scenes of its own, and a scene can’t hold others yet.") };
  if (/background picture/.test(r.why)) return { format, ...both("It has a background picture, which a scene can’t have yet.") };
  return { format, ...both(lacks ?? `It can’t be a scene here: ${r.why.replace(/\.$/, "")}.`) };
}

const markOf = (m: { id: string; hash: string }) => `${m.hash} ${m.id}`;
/** The scenes an answer has whole, by what names their content. */
function sent(status: EngineStatus): [string, EngineSequence][] {
  const marks = new Map(status.scenes?.map((m) => [m.id, markOf(m)]));
  return (status.state.sequences ?? []).flatMap((s) => (marks.has(s.id) ? [[marks.get(s.id)!, s]] : []));
}

/** What names the content of a scene: worked out once for each answer that brought it. */
const stamps = new WeakMap<EngineSequence, string>();
function stampOf(s: EngineSequence): string {
  let at = stamps.get(s);
  if (at === undefined) stamps.set(s, (at = hash([JSON.stringify(s)])));
  return at;
}

const versionFrom = (b: EngineBranch): FilmVersion => {
  // Nothing done in it yet: what there is to say is when it was made. Its newest step is another version's.
  const fresh = b.name !== MAIN && b.tip === b.origin;
  const last: EngineBranch["changed"] = fresh ? b.created : b.changed;
  const at = Date.parse(last?.at ?? "");
  return { name: b.name, title: titleOf(b.name, b.title), tip: b.tip, origin: b.origin ?? 0, ...(fresh ? { fresh } : {}), ...(Number.isNaN(at) ? {} : { at }), ...(last?.author ? { author: last.author } : {}), ...(last?.label ? { label: last.label } : {}) };
};

/** A first media_peaks decodes the whole file (later calls are cached): as long as the UI gave its own decode. */
const PEAKS_TIMEOUT_MS = 60_000;

/** How wide the picture of a scene is on the timeline and in the list, for a sharp screen. */
const SCENE_PICTURE_PX = 320;

/** A frame waits for the engine to start and for the stretch before it to stop; a stretch can be heavy. */
const PICTURE_TIMEOUT_MS = 120_000;

/** A project that was left keeps the engines beside its own so long (ms), for whoever comes straight back. */
const REST_MS = 60_000;

type SideEngine = "footage" | "peaks" | "agent" | "agent-claude" | "agent-codex" | "picture" | "layers";

/** The engine's own picture of a project at the revision shown (render_png, render_range). */
export interface EnginePicture {
  /** project_status's state, unknown parts included. */
  state: Record<string, unknown>;
  fps: Rational;
  /** Draw one timeline frame and give its URL. `name` is a file name without an extension; one drawn before is replaced. */
  frame(frame: number, name: string, signal: AbortSignal): Promise<string>;
  /** Draw frames [from, to) as a video and give its URL. `key` names what they show. */
  stretch(from: number, to: number, key: string, signal: AbortSignal): Promise<string>;
  /** The stretches among `keys` drawn before, by this run or an earlier one, with their URLs. */
  drawn(keys: readonly string[]): Promise<Map<string, string>>;
  /** Make room for one more. `plan`: every key in use; `last`: those that may go if nothing else is left, first one first. */
  room(plan: readonly string[], last: readonly string[]): Promise<{ removed: string[]; fits: boolean }>;
  /** Delete this project's stretches that aren't in `plan`. */
  prune(plan: readonly string[]): Promise<void>;
}

/** How soon a watched project whose catch-up read failed is tried again. */
const WATCH_RETRY_MS = 1000;

/** A project watched for changes made elsewhere (0.17 project_watch), and what has arrived since the last catch-up. */
interface Watch {
  changed: () => void;
  ended: () => void;
  /** project_watch answered: notices now arrive, and changedElsewhere needs no read. */
  live: boolean;
  /** The newest revision notice not yet applied. */
  notice?: RevisionNotice | undefined;
  /** The notices since the head last handed out, this app's own too: they say who made each step. */
  seen: RevisionNotice[];
  media: MediaNotice[];
  /** Read everything again (the tip moved before the watch began). */
  reload: boolean;
  /** Another film has taken the file's place, and it is still to be read. */
  replaced?: boolean;
}

type History = Pick<EditResult, "canUndo" | "canRedo" | "undoLabel">;

/** How many steps History asks for at once. */
const HISTORY_PAGE = 100;

/** A step in history_list's pages (contract 0.45.0). */
interface EngineStep {
  revision: number;
  parent?: number;
  kind: string;
  undoes?: number;
  redoes?: number;
  restores?: number;
  label?: string;
  author?: string;
  at?: string;
  changes?: NonNullable<HistoryRow["changes"]> & { /** The scenes it changed. */ sequences?: string[] };
  /** The branch whose state it took over (branch_to_main). */
  branch?: string;
}
function historyRow(s: EngineStep): HistoryRow {
  const of = s.undoes ?? s.redoes ?? s.restores;
  const at = s.at === undefined ? NaN : Date.parse(s.at);
  return { id: s.revision, kind: s.kind, ...(s.parent === undefined ? {} : { parent: s.parent }), ...(of === undefined ? {} : { of }), ...(s.branch ? { like: s.branch } : {}), ...(s.label ? { label: s.label } : {}), ...(s.author ? { author: s.author } : {}), ...(Number.isNaN(at) ? {} : { at }), ...(s.changes ? { changes: s.changes } : {}) };
}

/** An edit inside a scene, as the engine keeps it. */
const within = (o: unknown): { sequence: string; edit: EngineOp } | null => ((o as { op?: unknown }).op === "within" ? (o as { sequence: string; edit: EngineOp }) : null);

/** The edits `steps` made, once more, in the order given. */
const opsOf = (ops: ReadonlyMap<number, EngineOp[]>, steps: readonly Step[]): EngineOp[] => steps.flatMap((s) => ops.get(s.root) ?? []);

/** An edit that only sets how a track with nothing on it is (muted, hidden, its colour): no reason to end Redo. */
const setsEmptyTrack = (seq: Sequence, op: EditOp): boolean =>
  op.type === "batch" ? op.ops.length > 0 && op.ops.every((o) => setsEmptyTrack(seq, o)) : op.type === "track" && !seq.clips.some((c) => c.trackId === op.trackId);

/** What a status calls the step gone back to. */
const stepName = (revision: number, row: Row | undefined): string =>
  revision === 0 ? "the start" : row?.kind === "edit" && row.label ? `\u201c${rowName({ id: revision, kind: row.kind, label: row.label, ...(row.author ? { author: row.author } : {}) })}\u201d` : "an earlier step";

/** Whether a group brought back leaves what was done since in the film: a step in it that went back doesn't. */
const keepsLater = (g: Lost): boolean => g.steps.every((s) => s.restores === undefined);

let counter = 0;
const defaultId = () =>
  typeof crypto !== "undefined" && "randomUUID" in crypto ? crypto.randomUUID() : `b-${Date.now().toString(36)}-${(counter++).toString(36)}`;

const sharingOf = (t: EngineTelemetry): Sharing => ({ usage: t.usage, feedback: t.feedback, told: t.notice_shown, ...(t.forced_off ? { off: t.forced_off === "development" ? ("test" as const) : ("variable" as const) } : {}) });

/**
 * TomadaClient backed by the local engine over MCP. The engine owns the
 * project, its history and every check; this client translates and never
 * edits on its own. See README.md for the mapping rules.
 */
export class EngineClient implements TomadaClient {
  readonly mode = "engine" as const;

  private mcp: McpClient;
  /** close() was called: the engine's exit is expected, not a crash. */
  private closing = false;
  private exitListeners = new Set<() => void>();
  private readonly root: string;
  private readonly now: () => number;
  private readonly newId: () => string;
  private ready: Promise<ServerInfo> | null = null;
  private open = new Map<Id, Open>();
  private shown: Id | null = null;
  private recents: RecentProject[] = [];
  /** Session-only track settings (hidden, locked, colour) per project. */
  private localTracks = new Map<Id, Map<Id, LocalTrack>>();
  private addedAt = new Map<string, number>();
  private watches = new Map<Id, Watch>();

  constructor(
    transport: LineTransport,
    root: string,
    private readonly options: EngineClientOptions = {},
  ) {
    if (!isAbsolute(root)) throw new Error("The workspace root must be an absolute path.");
    this.root = stripVerbatim(root);
    this.mcp = this.attach(transport);
    this.now = options.now ?? Date.now;
    this.newId = options.newId ?? defaultId;
  }

  private attach(transport: LineTransport): McpClient {
    const mcp = new McpClient(transport, this.options.timeoutMs === undefined ? {} : { timeoutMs: this.options.timeoutMs });
    mcp.onNotification = (method, params) => this.notified(method, params);
    // The engine ending on its own (killed, crashed) is said at once, not at the next edit.
    void mcp.exitedPromise.then(() => {
      if (mcp !== this.mcp || this.closing) return;
      for (const w of [...this.watches.keys()]) this.endWatch(w);
      for (const cb of this.exitListeners) cb();
    });
    return mcp;
  }

  /** Called once each time the app's engine stops without close(). */
  onEngineExit(cb: () => void): () => void {
    this.exitListeners.add(cb);
    return () => this.exitListeners.delete(cb);
  }

  /**
   * Start the engine again after it stopped, on the same workspace (the export engine's spawner). Projects must be
   * opened again; nothing unsaved is lost, as the engine writes every commit.
   */
  get restartEngine(): (() => Promise<void>) | undefined {
    const spawn = this.options.exportEngine;
    if (!spawn) return undefined;
    return async () => {
      const old = this.mcp;
      const mcp = this.attach(await spawn());
      this.mcp = mcp;
      old.close(); // already ended, as a rule; if not, it isn't the app's engine any more
      this.ready = null;
      this.open.clear();
      this.watches.clear();
      await this.connect();
    };
  }

  /** Initialize and check the contract. Every call waits for this; call it early to fail fast. */
  connect(): Promise<ServerInfo> {
    this.ready ??= this.mcp.initialize().then((info) => {
      if (info.contract !== ENGINE_CONTRACT) {
        this.mcp.close();
        throw new EngineError(
          "unsupported",
          `This app needs engine contract ${ENGINE_CONTRACT}, but the engine reports ${info.contract ?? "no contract"}. Update the app and the engine together.`,
        );
      }
      return info;
    });
    return this.ready;
  }

  get serverInfo(): ServerInfo | null {
    return this.mcp.serverInfo;
  }

  /** Stop the engine (closes its stdin; it exits 0). */
  showing(projectId: Id | null): void {
    this.shown = projectId;
    this.reportShown(this.shownProject());
    this.restLater();
  }

  private resting: ReturnType<typeof setTimeout> | undefined;

  /** Look after a while whether engines can go, if nothing is shown then. There is one such timer at most. */
  private restLater(ms = REST_MS): void {
    clearTimeout(this.resting);
    this.resting = this.shown === null && !this.closing ? setTimeout(() => void this.rest(), ms) : undefined;
  }

  /**
   * Nothing of this client is on screen: the engines beside its own go, each some 40 MB, but for those that are or were
   * just at work, such as a chat's, which may want what they have loaded. Whatever needs one again starts it.
   */
  private async rest(): Promise<void> {
    if (this.closing || this.shown !== null) return;
    this.preview?.close();
    const engines = await Promise.all([...this.sideEngines].map(async ([kind, started]) => ({ kind, started, mcp: await started.catch(() => null) })));
    if (this.closing || this.shown !== null) return;
    let wait = Infinity;
    for (const { kind, started, mcp } of engines) {
      if (!mcp || this.sideEngines.get(kind) !== started) continue;
      if (mcp.idle < REST_MS) wait = Math.min(wait, REST_MS - mcp.idle);
      else {
        // Forgotten first: a call that comes now starts another.
        this.sideEngines.delete(kind);
        mcp.close();
      }
    }
    if (wait < Infinity) this.restLater(wait);
  }

  /** The shown project's absolute path and the revision the app shows (its head as last applied). */
  protected shownProject(): { path: string; branch: string; revision: number } | null {
    const p = this.shown === null ? undefined : this.open.get(this.shown);
    return p ? { path: joinRoot(this.root, p.rel), branch: p.branch, revision: p.head } : null;
  }

  /** Called when the shown project or its shown revision changes. The desktop client writes the session record. */
  protected reportShown(_shown: { path: string; branch: string; revision: number } | null): void {}

  /** Engines of their own beside this client's (with the export spawner), started on first use and again after one stops. */
  private readonly sideEngines = new Map<SideEngine, Promise<McpClient>>();

  private sideEngine(kind: SideEngine, label: string): Promise<McpClient> | null {
    const spawn = this.options.exportEngine;
    if (!spawn) return null;
    const running = this.sideEngines.get(kind);
    if (running) return running;
    const started: Promise<McpClient> = (async () => {
      const mcp = new McpClient(await spawn(kind.startsWith("agent")), { clientName: `tomada-desktop-${kind}` });
      void mcp.exitedPromise.then(() => {
        if (this.sideEngines.get(kind) === started) this.sideEngines.delete(kind);
      });
      const info = await mcp.initialize();
      if (info.contract !== ENGINE_CONTRACT) {
        mcp.close();
        throw new EngineError("unsupported", `The ${label} reports contract ${info.contract ?? "none"}, not ${ENGINE_CONTRACT}.`);
      }
      return mcp;
    })();
    this.sideEngines.set(kind, started);
    // Of a project that was left too: a chat goes on there, and its engine may have gone while it was thinking.
    if (this.shown === null) this.restLater();
    started.catch(() => {
      if (this.sideEngines.get(kind) === started) this.sideEngines.delete(kind);
    });
    return started;
  }

  /**
   * The engine media_peaks runs in. A whole-file decode can take seconds, and the engine answers one call at a time,
   * so with the export spawner it gets a read-only engine of its own and edits never wait behind it. Without one,
   * this client's engine.
   */
  private peaksMcp(): Promise<McpClient> {
    // Decodes queued at close() would otherwise start an engine nothing closes, holding the project's files open.
    if (this.closing) return Promise.reject(new EngineError("cancelled", "The client is closed."));
    return this.sideEngine("peaks", "waveform engine") ?? this.connect().then(() => this.mcp);
  }

  /**
   * An agent's Tomada tool call (agent-host/bridge.ts), run on an engine of its own. Never this client's: the watch
   * skips this client's own edits, so the open timeline catches the agent's like any other client's (project_watch).
   * Each provider has its own, whose name the engine keeps with its steps: History says whose they are.
   */
  agentTools(method: "tools/list" | "tools/call", params: unknown, signal?: AbortSignal, provider?: "claude" | "codex", onProgress?: (p: Progress) => void): Promise<unknown> {
    if (this.closing) return Promise.reject(new EngineError("cancelled", "The client is closed."));
    const engine = this.sideEngine(provider ? `agent-${provider}` : "agent", "agent's engine");
    if (!engine) return Promise.reject(new EngineError("unsupported", "Tomada's tools need an engine of their own, which this app can't start."));
    return engine.then((m) => m.forward(method, params, signal, onProgress));
  }

  close(): void {
    this.closing = true;
    clearTimeout(this.resting);
    this.preview?.close();
    for (const e of this.sideEngines.values()) void e.then((m) => m.close(), () => {});
    this.mcp.close();
  }

  private preview: PreviewAudio | null = null;

  /** Scheduled preview audio: a preview engine of its own (the export spawner), opened on first use. */
  previewAudio(projectId: Id, tracks?: Id[]): { engine: PreviewAudio; pin: PreviewPin } | null {
    const spawn = this.options.exportEngine;
    const o = this.open.get(projectId);
    if (!spawn || !o || this.held(o)) return null;
    this.preview ??= new PreviewAudio(spawn, ENGINE_CONTRACT);
    const numbers = tracks?.map(parseTrackId).filter((r): r is TrackRef => r?.stream === "audio").map((r) => r.track);
    const hidden = ((o.state.layer_groups as EngineLayerGroup[] | undefined) ?? []).filter((g) => g.hidden).map((g) => g.group);
    return { engine: this.preview, pin: { ...pinOf(o.rel, o.head, this.told(o).timeline, numbers, hidden, o.state.layers), ...inScene(o.id) } };
  }

  /** What the film plays at `place`, where it shows the open scene, on the scene's clock. `tracks`: the film's. */
  previewFilm(projectId: Id, place: FilmPlace, tracks?: Id[]): { engine: PreviewAudio; pin: PreviewPin } | null {
    const o = this.open.get(projectId);
    if (!o || sceneOf(projectId) === null || !this.whole.has(filmOf(projectId))) return null;
    const own = this.previewAudio(projectId);
    const film = this.previewAudio(this.filmAround(o).id, tracks);
    if (!own || !film) return null;
    const samples = (f: Frames) => Math.round((f * own.pin.rate * Number(own.pin.fps.d)) / Number(own.pin.fps.n));
    const at = { by: samples(place.by), from: samples(place.from), to: samples(place.to) };
    return { engine: own.engine, pin: { ...own.pin, film: { pin: film.pin, ...at }, sound: () => `film ${JSON.stringify(at)} ${JSON.stringify(film.pin.tracks)} ${film.pin.sound!()}` } };
  }

  /** The film's length in frames, its rate, and the name it was given. */
  lengthOf(projectId: Id): { fps: number; total: number; name?: string } | null {
    const { seq, name } = this.open.get(projectId) ?? {};
    return seq ? { fps: seq.fps, total: sequenceDuration(seq), ...(name ? { name } : {}) } : null;
  }

  filmsAt(projectId: Id): number {
    return this.films.get(fileOf(projectId)) ?? 0;
  }

  /** The state for what is drawn or heard from it: a clip that shows a scene changes when the scene does. */
  private told(o: Open): { state: Record<string, unknown>; timeline: EngineTimeline } {
    const { sequences, ...state } = o.state as { sequences?: EngineSequence[] };
    if (!sequences) return { state, timeline: o.timeline };
    const known = new Map(sequences.map((s) => [s.id, s]));
    const clips = o.timeline.clips.map((c) => {
      const s = known.get(sceneIn(c.media) ?? "");
      return s ? { ...c, scene: stampOf(s) } : c;
    });
    return { state, timeline: { ...o.timeline, clips } };
  }

  async projectFits(projectId: Id, file: string): Promise<ProjectFit> {
    const p = await this.require(projectId);
    const r = await this.mcp.callTool<EngineFit>("project_fits", { project: p.rel, file: relativeTo(this.root, file) ?? file }).catch((e: unknown) => {
      const code = e instanceof EngineError ? e.code : "";
      if (code === "unsafe_path") throw EngineError.own(code, "It lies outside the folder this film works in, so it can’t be read from here. Copy it in beside the film first.");
      throw code === "corrupt" ? EngineError.own(code, "It is no Tomada project, or it is damaged.") : e;
    });
    const [seconds, target] = [r.duration, r.target_duration].map((t) => (t === undefined ? 0 : toNumber(parseTime(t)))) as [number, number];
    // Less than a frame past it is on it, as the engine counts.
    const over = target && Math.round((seconds - target) * toNumber(parseTime(r.frame_rate ?? 1))) > 0 ? seconds - target : 0;
    return { seconds, ...(over ? { over } : {}), ...(r.effects_not_allowed?.length ? { effects: r.effects_not_allowed } : {}), layers: r.layers, clips: r.clips, sounds: r.sounds, ...(r.master_gain_db ? { gainDb: r.master_gain_db } : {}), ...(r.copies?.length ? { copies: r.copies, ...(r.room === undefined ? {} : { room: r.room }) } : {}), ...whyNot(r, formatOf(p.seq)) };
  }

  /** In an engine of its own: edits don't wait, and it takes back what it copied. */
  async copyFootage(projectId: Id, files: string[], { signal, onProgress }: { signal: AbortSignal; onProgress: (p: ExportProgress) => void }): Promise<FootageLeft[]> {
    const p = await this.require(projectId);
    const engine = this.closing ? null : this.sideEngine("footage", "copying engine");
    if (!engine) throw new EngineError("unsupported", "Copying needs an engine of its own, which this app can’t start.");
    const named = new Map(files.map((f) => [relativeTo(this.root, f) ?? f, f]));
    return this.whileLinking(async () => {
      const r = await (await engine).callTool<EngineFootage>("footage_copy", { project: p.rel, files: [...named.keys()] }, { signal, timeoutMs: LONGEST_CALL_MS, onProgress });
      for (const m of r.copied) this.linkedHere(p.rel, m);
      // Its own words are for an agent.
      return (r.left ?? []).map(({ file, name, why }) => ({ file: named.get(file) ?? file, why: !name ? "It, or a file it plays, changed or is gone." : /is not the one the project plays/.test(why) ? `${name} is another file now.` : `${name} can’t be read any more.` }));
    });
  }

  /** Its engine goes: what no step of the film uses by then goes with it. */
  async footageDone(projectId: Id, keep: boolean): Promise<Id[]> {
    const engine = await this.sideEngines.get("footage")?.catch(() => null);
    if (!engine) return [];
    try {
      if (keep) return [];
      return await this.whileLinking(async () => {
        const p = await this.require(projectId);
        const { taken_back: gone = [] } = await engine.callTool<EngineFootage>("footage_copy", { project: p.rel, undo: true });
        for (const hash of gone) {
          for (const o of this.open.values()) if (o.rel === p.rel) o.media.delete(hash);
          this.linkedIn(p.rel).delete(hash);
          this.takenBack.add(hash);
        }
        return gone;
      });
    } finally {
      this.sideEngines.delete("footage");
      engine.close();
    }
  }

  /** A small picture of a scene as it is now, from a third into it: by then most have begun. Drawn once for each `stamp`, and kept. */
  async scenePicture(projectId: Id, scene: Id, stamp: string, signal?: AbortSignal): Promise<string | null> {
    const o = this.open.get(filmOf(projectId));
    const [folder, url] = [this.options.previewFolder, this.options.mediaUrl];
    const s = o?.seq.scenes?.find((x) => x.id === scene);
    if (!o || !folder || !url || !s || s.stamp !== stamp || s.runs === 0 || this.held(o)) return null;
    this.previewStore ??= folder().then((f) => new PreviewStore(f));
    const store = await this.previewStore;
    const file = `scene-${stamp}.png`;
    if (!store.has(file)) {
      const engine = this.closing ? null : await this.sideEngine("layers", "layers’ engine");
      if (!engine) return null;
      const scale = Math.min(1, SCENE_PICTURE_PX / o.canvas.width);
      await engine.callTool("render_png", { project: o.rel, sequence: scene, revision: o.head, frame: Math.floor(s.runs / 3), scale, output: `${store.folder}/${file}`, overwrite: true }, { timeoutMs: PICTURE_TIMEOUT_MS, ...(signal ? { signal } : {}) });
      await store.added(file);
    }
    return url(joinRoot(this.root, `${store.folder}/${file}`)) ?? null;
  }

  livePicture(projectId: Id): { project: string; revision: number; copy?: number; sequence?: string } | null {
    const o = this.open.get(projectId);
    const copy = this.filmsAt(projectId);
    return o && !this.held(o) ? { project: o.rel, revision: o.head, ...(copy ? { copy } : {}), ...inScene(o.id) } : null;
  }

  private previewStore: Promise<PreviewStore> | null = null;

  /** The engine's own picture of the project as shown, drawn in an engine of its own so edits never wait for it. */
  enginePicture(projectId: Id): EnginePicture | null {
    const o = this.open.get(projectId);
    const folder = this.options.previewFolder;
    const url = this.options.mediaUrl;
    if (!o || !folder || !url || !this.options.exportEngine) return null;
    const { rel, head: revision, fps } = o;
    const told = this.told(o);
    const state = { ...told.state, canvas: o.canvas, timeline: told.timeline };
    if (this.held(o)) {
      const refuse = () => Promise.reject(EngineError.own("media", "Parts of the picture are missing until you allow this project’s files from outside its folder. Choose Allow in Media."));
      return { state, fps, frame: refuse, stretch: refuse, drawn: async () => new Map(), room: async () => ({ fits: true, removed: [] }), prune: async () => {} };
    }
    const store = () => {
      this.previewStore ??= folder().then((f) => new PreviewStore(f));
      this.previewStore.catch(() => (this.previewStore = null));
      return this.previewStore;
    };
    const urlOf = (s: PreviewStore, file: string) => {
      const at = url(joinRoot(this.root, `${s.folder}/${file}`));
      if (!at) throw new EngineError("unsupported", "The preview can’t be read here.");
      return at;
    };
    const draw = async (tool: string, file: string, args: object, call: CallOptions) => {
      if (this.closing) throw new EngineError("cancelled", "The client is closed.");
      const s = await store();
      const engine = await this.sideEngine("picture", "preview engine")!;
      await engine.callTool(tool, { project: rel, ...inScene(o.id), revision, output: `${s.folder}/${file}`, overwrite: true, ...args }, call);
      await s.added(file);
      return urlOf(s, file);
    };
    // Its own prefix, so what this project no longer uses can go without touching another's.
    const prefix = `part-${nameOf([o.id])}-`;
    const file = (key: string) => `${prefix}${key}.mp4`;
    const files = (keys: readonly string[]) => new Set(keys.map(file));
    return {
      state,
      fps,
      frame: (frame, name, signal) => draw("render_png", `${name}.png`, { frame }, { signal, timeoutMs: PICTURE_TIMEOUT_MS }),
      drawn: async (keys) => {
        const s = await store();
        return new Map(keys.filter((k) => s.has(file(k))).map((k) => [k, urlOf(s, file(k))]));
      },
      room: async (plan, last) => {
        const r = await (await store()).room(prefix, files(plan), last.map(file));
        const gone = new Set(r.removed);
        return { fits: r.fits, removed: last.filter((k) => gone.has(file(k))) };
      },
      prune: async (plan) => (await store()).prune(prefix, files(plan)),
      stretch: (from, to, key, signal) =>
        // A progress token, as the engine's cancellable calls expect.
        draw("render_range", file(key), { start: framesToTime(from, fps), end: framesToTime(to, fps), minutes: 0 }, { signal, timeoutMs: PICTURE_TIMEOUT_MS, onProgress: () => {} }),
    };
  }

  /** In an engine of its own: the picture's may be busy drawing ahead for seconds. */
  async layerBox(projectId: Id, layer: Id, frame: number): Promise<(Rect & { mid?: { x: number; y: number } }) | null> {
    const { ink_bounds: ink, mid } = await this.inspectLayer(projectId, layer, frame);
    return ink ? { ...ink, ...(mid ? { mid } : {}) } : null;
  }

  async layerBoxes(projectId: Id, frame: number): Promise<Map<Id, Rect & { mid?: { x: number; y: number } }> | null> {
    const o = this.open.get(projectId);
    const engine = await this.partsEngine();
    if (!o || !engine) return null;
    const { items } = await engine.callTool<{ items: EngineItemBox[] }>("layer_inspect", { project: o.rel, ...inScene(o.id), revision: o.head, frame });
    const known = new Map((o.seq.layers ?? []).map((l) => [l.id, l]));
    return new Map(
      items.flatMap((i): [Id, Rect & { mid?: { x: number; y: number } }][] => {
        const l = i.layer === undefined ? undefined : known.get(i.layer);
        if (!l) return [];
        // Its own box's middle is where it turns, unless it is on the move: then it isn't where it rests.
        const still = !l.path && !l.moves?.some(([a, b]) => frame >= Math.floor(a) && frame <= Math.ceil(b)) && !this.anchored(o, l.id);
        const mid = { x: (i.corners[0]![0] + i.corners[2]![0]) / 2, y: (i.corners[0]![1] + i.corners[2]![1]) / 2 };
        return [[l.id, { ...i.bounds, ...(still ? { mid } : {}) }]];
      }),
    );
  }

  /** The layers' engine, when it draws parts of a frame and says where everything in one lies: its tools say so. */
  private async partsEngine(): Promise<McpClient | null> {
    const engine = this.closing ? null : await this.sideEngine("layers", "layers’ engine");
    if (!engine) return null;
    if (this.parts?.engine !== engine) {
      const can = engine.forward("tools/list", {}).then((r) => !!(r as { tools?: { name: string; inputSchema?: { properties?: object } }[] }).tools?.some((t) => t.name === "render_png" && "without" in (t.inputSchema?.properties ?? {})));
      this.parts = { engine, can: can.catch(() => false) };
    }
    return (await this.parts.can) ? engine : null;
  }
  private parts: { engine: McpClient; can: Promise<boolean> } | null = null;

  private anchored(o: Open, layer: Id): boolean {
    return !!(o.state.layers as { id: string; anchor?: unknown }[] | undefined)?.find((l) => l.id === layer)?.anchor;
  }

  /** The files for drag pictures: this window's own, written over in turn. Two sets, as one may still be on screen. */
  private readonly dragFiles = { mine: Math.random().toString(36).slice(2, 8), set: 0 };

  /** In the layers' engine too: a hand is waiting, and the picture's may be seconds into something else. */
  async frameParts(projectId: Id, ids: Id[], frame: number, signal?: AbortSignal): Promise<FrameParts | null> {
    const o = this.open.get(projectId);
    const folder = this.options.previewFolder;
    if (!o || !folder || !this.options.mediaUrl || this.held(o)) return null;
    const engine = await this.partsEngine();
    if (!engine) return null;
    this.previewStore ??= folder().then((f) => new PreviewStore(f));
    const store = await this.previewStore;
    const { items } = await engine.callTool<{ items: EngineItemBox[] }>("layer_inspect", { project: o.rel, ...inScene(o.id), revision: o.head, frame }, signal ? { signal } : {});
    const dissolve = dissolveAt(o.seq, frame);
    const stack = stackOf(items, ids, dissolve ? [dissolve.from, dissolve.to] : []);
    // Never an empty `only`: that is the whole frame.
    if (!stack?.length) return null;
    const set = (this.dragFiles.set = 1 - this.dragFiles.set);
    const what = nameOf([o.id, String(o.head), String(frame), ...ids]);
    const draw = async (part: string, args: object): Promise<FramePart | null> => {
      const file = `drag-${this.dragFiles.mine}-${set}-${part}.png`;
      const r = await engine.callTool<{ region?: Rect }>("render_png", { project: o.rel, ...inScene(o.id), revision: o.head, frame, output: `${store.folder}/${file}`, overwrite: true, ...args }, { timeoutMs: PICTURE_TIMEOUT_MS, ...(signal ? { signal } : {}) });
      await store.added(file);
      const url = this.options.mediaUrl!(joinRoot(this.root, `${store.folder}/${file}`));
      const { x0, y0, x1, y1 } = r.region ?? { x0: 0, y0: 0, x1: o.canvas.width, y1: o.canvas.height };
      // No region is nothing to show, but for the rest: that is the whole frame.
      return url && (r.region || part === "rest") ? { url: `${url}?${what}`, region: { x: x0, y: y0, width: x1 - x0, height: y1 - y0 } } : null;
    };
    // Without what lies over them too: laid back on top, something see-through would show twice.
    const rest = await draw("rest", { without: stack.flatMap((r) => r.items) });
    if (!rest) return null;
    const runs: FrameParts["runs"] = [];
    for (const [i, { moves, items: only }] of stack.entries()) {
      const part = await draw(`run${i}`, { only });
      if (part) runs.push({ ...part, moves });
    }
    return runs.some((r) => r.moves) ? { rest: rest.url, runs } : null;
  }

  async layerMiddle(projectId: Id, layer: Id): Promise<{ x: number; y: number } | null> {
    return (await this.inspectLayer(projectId, layer)).mid;
  }

  async sceneMaterials(projectId: Id, layer: Id): Promise<Map<string, { name: string; color: string }[]>> {
    const o = this.open.get(projectId);
    const engine = this.closing ? null : this.sideEngine("layers", "layers’ engine");
    if (!o || !engine) return new Map();
    const { parts = [] } = await (await engine).callTool<{ parts?: { id: string; materials?: Record<string, { color?: string }> }[] }>("layer_inspect", { project: o.rel, ...inScene(o.id), revision: o.head, layer });
    return new Map(parts.map((p) => [p.id, Object.entries(p.materials ?? {}).flatMap(([name, m]) => (m.color ? [{ name, color: m.color }] : []))]));
  }

  private async inspectLayer(projectId: Id, layer: Id, frame?: number): Promise<{ ink_bounds?: Rect | null; mid: { x: number; y: number } | null }> {
    const o = this.open.get(projectId);
    const engine = this.closing ? null : this.sideEngine("layers", "layers’ engine");
    if (!o || !engine) return { mid: null };
    const r = await (await engine).callTool<{ ink_bounds?: Rect | null; line_box?: Rect | null }>("layer_inspect", { project: o.rel, ...inScene(o.id), revision: o.head, layer, ...(frame === undefined ? {} : { frame }) });
    // It turns about its anchor, which is the middle of its box unless an agent moved it.
    const { x, y } = (o.state.layers as { id: string; anchor?: { x: number; y: number } }[] | undefined)?.find((l) => l.id === layer)?.anchor ?? { x: 0.5, y: 0.5 };
    const b = r.line_box;
    return { ink_bounds: r.ink_bounds ?? null, mid: b ? { x: b.x0 + (b.x1 - b.x0) * x, y: b.y0 + (b.y1 - b.y0) * y } : null };
  }

  /** Everything about what is sent to us goes through one tool, which answers how things are (0.69.0, docs/telemetry.md). */
  private async telemetry(set: { usage?: boolean; feedback?: boolean; notice_shown?: true; models?: readonly string[]; recent?: number } = {}): Promise<EngineTelemetry> {
    return this.mcp.callTool<EngineTelemetry>("telemetry", set);
  }

  async sharing(): Promise<Sharing> {
    return sharingOf(await this.telemetry());
  }

  async setSharing({ usage, feedback, told }: Partial<Pick<Sharing, "usage" | "feedback" | "told">>): Promise<Sharing> {
    return sharingOf(await this.telemetry({ ...(usage === undefined ? {} : { usage }), ...(feedback === undefined ? {} : { feedback }), ...(told ? { notice_shown: true as const } : {}) }));
  }

  async feedbackSent(): Promise<FeedbackSent> {
    const { feedback_sent: count, sent_file: file, recent } = await this.telemetry({ recent: 50 });
    return { count, file, ...(recent ? { reports: recent.map(({ at, status, message: { kind, text } }) => ({ at: Date.parse(at), kind, text, ...(status === "sent" ? {} : { not: status }) })) } : {}) };
  }

  modelsUsed(models: readonly string[]): void {
    // Only counted: no answer is held up or fails for it.
    if (models.length && !this.unsupported("sharing")) void this.telemetry({ models }).catch(() => {});
  }

  async allowEffects(projectId: Id): Promise<void> {
    const p = await this.require(projectId);
    const r = await this.mcp.callTool<{ notes?: string[] }>("effect_allow", { project: p.rel });
    // Allowed only until that engine stops, and the pictures are drawn by another.
    if (r.notes?.length) throw EngineError.own("io", `Tomada couldn’t save that these effects are allowed, so it can’t draw them yet. ${r.notes.join(" ")}`);
  }

  /**
   * Whether a clip, the matte on one, or a video in a 3D scene uses a file the user hasn't allowed, or one not heard of yet. The engine must not draw or play the timeline then: it looks for
   * the file's folder before it refuses one outside its root.
   */
  private held(p: Open): boolean {
    return this.filesOf(p).some((hash) => {
      const m = p.media.get(hash);
      return !m || this.unlooked(p, m);
    });
  }

  /** Every file that drawing or playing it needs, by hash: of its clips, their mattes and its 3D scenes, and the same of each scene of the film. */
  private filesOf(p: Open): string[] {
    const scenes = (p.state.sequences as EngineSequence[] | undefined) ?? [];
    const known = new Set(scenes.map((s) => sceneAsset(s.id)));
    const clips = [...p.timeline.clips, ...scenes.flatMap((s) => s.clips ?? [])];
    // A scene is no file, but only one that is there. A matte on its clip is one all the same.
    const files = clips.filter((c) => !known.has(c.media) && !this.isMade(p, c)).map((c) => c.media);
    const mattes = clips.map((c) => (c.mask as { matte?: unknown } | undefined)?.matte).filter((m) => typeof m === "string");
    return [...new Set([...files, ...mattes, ...[p.state.layers, ...scenes.map((s) => s.layers)].flatMap(mediaInLayers)])];
  }

  /**
   * Whether a clip's sound is made, so that there is no file to look for. Only where its hash is none of a file's: else a film could call
   * one so to get past `held`. Nor a file's name in its place, which media_peaks would look up, nor a picture.
   */
  private isMade(p: Open, c: EngineClip): boolean {
    return !!c.sound && c.stream === "audio" && /^[0-9a-f]{64}$/.test(c.media) && !p.media.has(c.media);
  }

  /** By its path, not its hash: the same bytes can be relinked to a file somewhere else. */
  private unlooked(p: Open, m: EngineMedia): boolean {
    return outsideWorkspace(this.root, m.path) && !p.opened.has(m.path);
  }

  /** The user's answer about media outside the project's folder; every asset again, as it is after it. */
  async answerOutsideMedia(projectId: Id, assetIds: Id[], allow: boolean): Promise<{ media: MediaAsset[]; note: string | null }> {
    const p = await this.require(projectId);
    const paths = assetIds.map((id) => p.media.get(id)).filter((m) => m !== undefined).map((m) => mediaPath(this.root, m.path));
    const note = (await this.options.answerOutsideMedia?.(joinRoot(this.root, p.rel), paths, allow)) ?? null;
    return { media: await this.assets(p), note };
  }

  unsupported(cap: Capability): string | null {
    switch (cap) {
      case "importFiles":
      case "createFromFiles":
        return "Files dropped from the browser can’t reach the engine. Choose files with the Import dialog.";
      case "export":
        return null;
      case "importPaths":
      case "redo":
        return null;
      case "transcribe":
        return "Auto captions are coming later. For now, import an SRT file or ask the chat to add captions.";
      case "exportSettings":
        return "The engine exports at the project’s own size, frame rate and format for now.";
      case "exportProject":
        return null;
      case "captionFont":
        return CAPTION_FONT;
      case "captionLook":
        return this.olderThan("0.50.0") ? CAPTION_LOOK : null;
      case "spokenWord":
        return this.olderThan("0.72.0") ? CAPTION_LOOK : null;
      case "layers":
      case "removeLayers":
        return this.layersTooOld();
      case "sharing":
        return this.olderThan("0.69.0") ? "This Tomada’s engine sends nothing." : null;
      case "blend":
        return this.olderThan("0.63.0") ? "This Tomada’s engine is too old for this. Update Tomada." : null;
      case "layerState":
        return this.keepsState ? null : LAYER_STATE;
      case "link":
        return this.keepsLinks ? null : LINKS;
      case "speed":
      case "hold":
        return this.setsSpeed ? null : CLIP_SPEED;
      case "heldKeys":
        return this.olderThan("0.56.0") ? HELD_KEYS : null;
      case "addScene":
      case "fitScene":
      case "nameScene":
      case "sceneSound":
      case "makeScene":
      case "apartScene":
      case "importScenes":
        return this.olderThan("0.103.0") ? "This Tomada’s engine has no scenes yet." : null;
      case "group":
      case "renameGroup":
      case "moveGroup":
      case "groupState":
      case "removeGroup":
        return this.groupsClips ? null : CLIP_GROUPS;
      default:
        return UNSUPPORTED_EDITS[cap] ?? null;
    }
  }

  /** Text and graphics have times and keyframes of their own since contract 0.38: an older engine refuses a change to them. */
  private layersTooOld(): string | null {
    const contract = this.serverInfo?.contract;
    if (!contract || !this.olderThan(LAYERS_SINCE)) return null;
    return `This Tomada’s engine is too old to change text and graphics by hand (it is ${contract}, and that needs ${LAYERS_SINCE}). Update Tomada, or ask the chat.`;
  }

  private olderThan(version: string): boolean {
    const contract = this.serverInfo?.contract;
    return !contract || !parseVersion(contract) || compareVersions(contract, version) < 0;
  }

  /** Whether it stores which clips belong together. */
  private get keepsLinks(): boolean {
    return !this.olderThan("0.50.0");
  }

  /** Whether its groups can hold clips and captions. */
  private get groupsClips(): boolean {
    return !this.olderThan("0.52.0");
  }

  /** Whether it has set_speed. An engine of 0.50.0 went out without. */
  private get setsSpeed(): boolean {
    return !this.olderThan("0.51.0");
  }

  /** Whether hide and lock are the project's; with an older engine a track's are this client's, for the session. */
  private get keepsState(): boolean {
    return !this.olderThan(STATE_SINCE);
  }

  unsupportedEdit(op: EditOp, seq: Sequence): string | null {
    if (op.type === "batch") return op.ops.map((o) => this.unsupportedEdit(o, seq)).find((r) => r !== null) ?? null;
    if (op.type === "removeTrack") return removeTrackUnsupported(seq, op.trackId);
    return this.unsupported(op.type);
  }

  /* ---------------------------------------------------------- projects */

  /** Recents are kept for this session only; the engine has no list of projects. */
  async listRecents(): Promise<RecentProject[]> {
    return [...this.recents].sort((a, b) => b.openedAt - a.openedAt);
  }

  async removeRecent(id: Id): Promise<void> {
    this.recents = this.recents.filter((r) => r.id !== id);
  }

  async restoreRecent(recent: RecentProject): Promise<void> {
    if (!this.recents.some((r) => r.id === recent.id)) this.recents.push(recent);
  }

  async createProject({ name, folder, settings = {} }: NewProject): Promise<Project> {
    const trimmed = name.trim();
    if (!trimmed) throw new EngineError("invalid_request", "Enter a project name.");
    if (/[\\/:*?"<>|]/.test(trimmed)) throw new EngineError("invalid_request", "Names can’t contain \\ / : * ? \" < > |");
    const dir = this.folderInRoot(folder);
    const rel = dir ? `${dir}/${trimmed}.toma` : `${trimmed}.toma`;
    await this.connect();
    const status = await this.mcp.callTool<EngineStatus>("project_create", {
      project: rel,
      width: settings.width ?? NEW_PROJECT.width,
      height: settings.height ?? NEW_PROJECT.height,
      frame_rate: settings.rate ?? NEW_PROJECT.frameRate,
      ...(settings.audioRate ? { audio_rate: settings.audioRate } : {}),
    });
    // A project made where another one was has nothing of its history.
    this.visits.set(rel, { floor: status.head_revision, rows: new Map() });
    this.open.delete(rel);
    let project = await this.load(rel, status);
    // The target is an edit (0.24 set_target_duration): the project's first undoable step.
    if (settings.target) {
      await this.applyEdit(rel, { type: "settings", patch: { target: settings.target } }, "Set target duration");
      project = await this.projectOf(this.open.get(rel)!);
    }
    this.remember(project);
    return project;
  }

  /** The id is the .toma path relative to the workspace root. */
  /** `quick`: don't wait to see whether its files are there; `lookAgain` says. */
  async openProject(id: Id, options: { quick?: boolean } = {}): Promise<Project> {
    const was = this.open.get(id);
    const left = was && { head: was.head, hash: was.hash };
    const films = this.filmsAt(id);
    const project = await this.read(id, options);
    const [w, head] = [this.watches.get(id), this.open.get(id)?.head ?? 0];
    const from = left?.head ?? head;
    // The notices don't say in which scene a step was made; the history does.
    const hasScenes = !!(project.film ?? project.sequence).scenes?.length;
    // Of a film that took the last one's place no step is news, and none of its past is this one's.
    const other = films !== this.filmsAt(id);
    this.brought.set(id, other ? undefined : ((hasScenes ? undefined : this.madeBy(w, from, head)) ?? (w?.live && head > from ? ((await this.toldBy(project, from, head)) ?? this.madeBy(w, from, head)) : undefined)));
    if (w) w.seen = w.seen.filter((n) => n.revision > head);
    // Into a scene or back out of one is no opening: the film is still the one that is shown.
    if (this.shown === null || filmOf(id) !== filmOf(this.shown)) this.opened(id, other ? undefined : left);
    return project;
  }

  /**
   * Where Undo stops, and the engine's rows as far as they are known: all else is worked out from them (steps.ts). Kept
   * when the engine is started again.
   */
  private readonly visits = new Map<Id, { floor: number; rows: Map<number, Row>; /** The head at which no undone step would change anything. */ idle?: number; /** Bring back was refused, and the way cleared since is for that. */ refused?: boolean }>();

  /** How many films have taken the place of the one first read from each file: two of them can have the same revision number. */
  private readonly films = new Map<string, number>();

  /** Whether `status` is of another film than the one read before: a version only ever goes on from where it was. */
  private otherFilm(id: Id, status: EngineStatus): boolean {
    const was = this.open.get(id);
    return !!was && (status.head_revision < was.head || (status.head_revision === was.head && status.state_hash !== was.hash));
  }

  /** Another film is in this file's place: what is known of any version of the last one goes. */
  private forget(file: string): void {
    this.films.set(file, (this.films.get(file) ?? 0) + 1);
    for (const kept of [this.visits, this.open, this.whole]) for (const id of [...kept.keys()]) if (fileOf(id) === file) kept.delete(id);
    this.branches.delete(file);
  }

  /** Opened, not read again: Undo starts from here, unless it is as this client last showed it (`left`). */
  private opened(id: Id, left: { head: number; hash: string } | undefined): void {
    const p = this.open.get(id)!;
    const v = this.visits.get(filmOf(id))!;
    const known = v.rows.get(p.head)?.state_hash;
    // Another file in its place: none of what is known is its history.
    if (p.head < v.floor || (known && known !== p.hash)) v.rows.clear();
    if (p.head !== left?.head || p.hash !== left.hash) v.floor = p.head;
  }

  private async read(id: Id, { quick = false }: { quick?: boolean }): Promise<Project> {
    await this.connect();
    const open = this.open.get(id);
    const watch = this.watches.get(id);
    if (open && sceneOf(id) === null && watch?.live && !watch.reload && (watch.notice || watch.media.length)) {
      try {
        const caught = await this.catchUp(open, watch);
        if (caught) return caught;
      } catch {
        // The diff failed (a timeout, a revision the file lacks): the whole read below covers what it would have.
      }
    }
    // Into a scene or back: all of it is known already.
    const known = watch ? undefined : this.fresh(id);
    // Cleared before the read: a notice that arrives during it is newer and stays.
    const replaced = watch?.replaced ?? false;
    if (watch) Object.assign(watch, { reload: false, replaced: false, notice: undefined, media: [] });
    let status: EngineStatus;
    try {
      status = known ?? (await this.ask(id));
    } catch (e) {
      // It may lack this version: whatever of it is shown instead is another film's.
      if (replaced) this.films.set(fileOf(id), this.filmsAt(id) + 1);
      // Pushed, nothing else would ask again: keep the change pending and wake the watcher in a second, as a poll would.
      if (watch && this.watches.get(id) === watch) {
        watch.reload = true;
        watch.replaced ||= replaced;
        setTimeout(() => this.watches.get(id) === watch && watch.changed(), WATCH_RETRY_MS);
      }
      throw e;
    }
    if (replaced || this.otherFilm(id, status)) this.forget(fileOf(id));
    this.keep(id, status);
    const project = await this.load(id, seenFrom(id, status), quick);
    this.remember(project);
    return project;
  }

  async createProjectFromFiles(): Promise<{ project: Project; result: ImportResult }> {
    throw new EngineError("unsupported", this.unsupported("createFromFiles")!);
  }

  /* ------------------------------------------------------------- media */

  async importFiles(): Promise<ImportResult> {
    throw new EngineError("unsupported", this.unsupported("importFiles")!);
  }

  /**
   * Link files already inside the workspace root. A file outside it is
   * rejected: copying it in is the host's job. Importing the same bytes again
   * returns the asset already there.
   */
  /**
   * Link `assetId` to the file at `absPath` (inside the root): media_import of the same bytes relinks it by hash,
   * so every clip using it plays it from there. A file with other contents can't stand in for it: the engine adds it
   * as new media, which is returned (its id isn't `assetId`), and `assetId` stays as it was.
   */
  async relinkMedia(projectId: Id, assetId: Id, absPath: string): Promise<MediaAsset> {
    const p = await this.require(projectId);
    const was = p.media.get(assetId);
    if (!was) throw new EngineError("not_found", "That media isn’t in this project any more.");
    const rel = relativeTo(this.root, absPath);
    if (rel === null) throw EngineError.own("media", `${basename(absPath)} is outside ${this.root}. Copy it into that folder first.`);
    return this.asset(await this.link(p, rel), p);
  }

  /** Imports of this app's own under way: until one has answered, its notice looks like someone else's. */
  private linking = 0;
  /** Where this app linked each file of a project, the last place last: the same file can lie at two. */
  private readonly linked = new Map<string, Map<string, string[]>>();
  /** What it copied for projects that then didn’t come in: that it went again is no news. */
  private readonly takenBack = new Set<string>();
  private linkedIn(rel: string): Map<string, string[]> {
    let own = this.linked.get(rel);
    if (!own) this.linked.set(rel, (own = new Map()));
    return own;
  }
  private linkedHere(rel: string, m: EngineMedia): void {
    const own = this.linkedIn(rel);
    own.set(m.hash, [...(own.get(m.hash) ?? []).filter((at) => at !== m.path), m.path]);
  }
  private async whileLinking<T>(work: () => Promise<T>): Promise<T> {
    this.linking++;
    try {
      return await work();
    } finally {
      this.linking--;
      // What came meanwhile was left: now it can be told whose it is.
      if (!this.linking) for (const w of this.watches.values()) if (w.media.length) w.changed();
    }
  }
  private link(p: Open, rel: string): Promise<EngineMedia> {
    return this.whileLinking(async () => {
      const m = await this.mcp.callTool<EngineMedia>("media_import", { project: p.rel, path: rel });
      // Read again meanwhile, the project is another object.
      (this.open.get(p.id) ?? p).media.set(m.hash, m);
      p.media.set(m.hash, m);
      this.linkedHere(p.rel, m);
      return m;
    });
  }

  /** Where `assetId`'s file is, as an absolute path, or null when the project has no such media. */
  protected async mediaFile(projectId: Id, assetId: Id): Promise<string | null> {
    const m = (await this.require(projectId)).media.get(assetId);
    return m ? mediaPath(this.root, m.path) : null;
  }

  async importPaths(projectId: Id, paths: string[]): Promise<ImportResult> {
    const p = await this.require(projectId);
    const imported: MediaAsset[] = [];
    const rejected: ImportResult["rejected"] = [];
    for (const path of paths) {
      const name = basename(path);
      const rel = isAbsolute(path) ? relativeTo(this.root, path) : null;
      if (!rel) {
        rejected.push({ name, reason: `It’s outside the project workspace (${this.root}). Copy it into the workspace first.` });
        continue;
      }
      try {
        const m = await this.link(p, rel);
        if (imported.some((a) => a.id === m.hash)) continue;
        imported.push(await this.asset(m, p));
      } catch (e) {
        rejected.push({ name, reason: (e as Error).message });
      }
    }
    return { imported, rejected };
  }

  /* ------------------------------------------------------------- edits */

  /**
   * Edits and undos run one at a time. Each names the head revision it was
   * planned on, and the head only moves once the engine answers, so two in
   * flight at once (a second drop released before the first one's edit came
   * back) would send the same head and the second would fail as stale.
   */
  private history: Promise<unknown> = Promise.resolve();
  private inOrder<T>(step: () => Promise<T>): Promise<T> {
    const run = this.history.then(step);
    this.history = run.catch(() => {});
    return run;
  }

  applyEdit(projectId: Id, op: EditOp, label?: string): Promise<EditResult> {
    return this.inOrder(() => this.applyEditNow(projectId, op, label));
  }

  private async applyEditNow(projectId: Id, op: EditOp, label?: string): Promise<EditResult> {
    const p = await this.require(projectId);
    const plan = newPlan(p);
    const ops = toEngineOps(op, { ...p, cues: p.timeline.captions?.cues ?? [], keepsState: this.keepsState, keepsLinks: this.keepsLinks, setsSpeed: this.setsSpeed, groupsClips: this.groupsClips, spokenWord: this.unsupported("spokenWord") === null }, plan);
    if (ops.length === 0) {
      if (plan.local.size === 0) return { sequence: structuredClone(p.seq), ...this.historyOf(p), changed: false };
      // Only session-held track settings changed: no engine revision, no undo step.
      this.setLocal(projectId, plan.local);
      p.seq = withLocalTracks(p.seq, this.localTracks.get(projectId), p.storedSolo, this.keepsState);
      return { sequence: structuredClone(p.seq), ...this.historyOf(p), local: true };
    }
    const waiting = this.historyOf(p).canRedo;
    // Known before the edit, so that what it puts out of reach can be offered with it.
    if (waiting) await this.steps(p).catch(() => null);
    const id = this.newId();
    const r = await this.commit(projectId, p, ops, label, setsEmptyTrack(p.seq, op) ? batchId.aside(id) : id, plan.local);
    const lost = waiting && !r.canRedo ? this.stepsAt(p)?.lost.at(-1) : undefined;
    // With a step in it that went back, this edit would leave the film: that is no offer to make beside it.
    if (lost && keepsLater(lost)) r.endedRedo = true;
    return r;
  }

  private async commit(projectId: Id, p: Open, ops: EngineOp[], label: string | undefined, batch: string, local: Map<Id, LocalTrack> = new Map()): Promise<EditResult> {
    // A project that is brought in links its files here: those are this app's own doing too, and not news from elsewhere.
    const brings = ops.some((o) => o.op === "set_sequence" && "file" in o && o.file !== undefined);
    if (!brings) return this.commitNow(projectId, p, ops, label, batch, local);
    const had = new Set([...p.media.values()].map((m) => `${m.hash} ${m.path}`));
    return this.whileLinking(async () => {
      const r = await this.commitNow(projectId, p, ops, label, batch, local);
      for (const m of p.media.values()) if (!had.has(`${m.hash} ${m.path}`)) this.linkedHere(p.rel, m);
      return r;
    });
  }

  private async commitNow(projectId: Id, p: Open, ops: EngineOp[], label: string | undefined, batch: string, local: Map<Id, LocalTrack>): Promise<EditResult> {
    // Never retried here: a stale head is thrown for the UI to reload.
    const commit = await this.mcp.callTool<EngineCommit>("edit_apply", {
      project: p.rel,
      ...onBranch(p.id),
      ...inScene(p.id),
      expected_revision: p.head,
      batch_id: batch,
      ops,
      ...(label ? { label } : {}),
    });
    this.setLocal(projectId, local);
    this.note(projectId, { revision: commit.revision, parent: commit.parent, kind: "edit", label: label ?? null, batch_id: batch, state_hash: commit.state_hash });
    const moves = trackMovesIn(ops);
    if (moves) p.trackMoves.set(commit.revision, moves);
    const fps = p.seq.fps;
    await this.refresh(projectId, p, moves);
    const r = await this.result(p, fps);
    const notes = commit.notes?.filter((n) => !FOR_AGENTS.test(n));
    if (notes?.length) r.notes = notes;
    return r;
  }

  /** The sequence and history after a change, with every asset again when the frame rate moved (asset durations are frames). */
  private async result(p: Open, fpsBefore: number): Promise<EditResult> {
    const r: EditResult = { sequence: structuredClone(p.seq), ...this.historyOf(p) };
    if (p.seq.fps !== fpsBefore) r.media = await this.assets(p);
    return r;
  }

  /** This client's own commit, as a row of the history. */
  private note(projectId: Id, row: Row): void {
    const scene = sceneOf(projectId);
    this.visits.get(filmOf(projectId))?.rows.set(row.revision, { ...row, ...(scene !== null && row.kind === "edit" ? { scene } : {}), author: PERSON });
  }

  private stepsAt(p: Open): Steps | null {
    const v = this.visits.get(filmOf(p.id));
    const own = this.lineOf(p);
    return v && own ? stepsOf(v.floor, own.head, own.rows) : null;
  }

  /** The history as Undo sees it: of the film all of it, in a scene only what was done there. Null while something in it isn't known. */
  private lineOf(p: Open): { rows: ReadonlyMap<number, Row>; head: number } | null {
    const v = this.visits.get(filmOf(p.id));
    const scene = sceneOf(p.id);
    return !v ? null : scene === null ? { rows: v.rows, head: p.head } : inOneScene(v.floor, p.head, v.rows, scene);
  }

  /** The steps up to the head shown. Asks the engine only when something it doesn't know came in between. */
  private async steps(p: Open): Promise<Steps | null> {
    const known = this.stepsAt(p);
    if (known) return known;
    await this.learn(p);
    return this.stepsAt(p);
  }

  /**
   * The whole history from the engine. What the edits did is only passed on: it can be megabytes. Every version's steps, so
   * no `branch`: that would give pages of one line, without the operations. Which are in this version its parents say.
   */
  private async learn(p: Open, mcp: McpClient = this.mcp): Promise<Map<number, EngineOp[]>> {
    const { revisions } = await mcp.callTool<{ revisions: (Row & { ops?: EngineOp[] })[] }>("history_list", { project: p.rel });
    const { rows } = this.visits.get(filmOf(p.id))!;
    for (const { ops, ...row } of revisions) {
      const back = ops?.find((o) => (o as { op: string }).op === "restore_state") as unknown as { revision: number } | undefined;
      const [scene, another] = [...new Set((ops ?? []).map((o) => within(o)?.sequence ?? null))];
      rows.set(row.revision, { ...row, ...(back && row.kind === "edit" ? { restores: back.revision } : {}), ...(scene && another === undefined ? { scene } : {}) });
    }
    // In a scene its edits are made again as they were asked for there.
    const here = sceneOf(p.id);
    const asked = (o: EngineOp) => {
      const w = within(o);
      return w && w.sequence === here ? w.edit : o;
    };
    return new Map(revisions.map((r) => [r.revision, (r.ops ?? []).map(asked)]));
  }

  /**
   * What Undo and Redo can do once the steps are known, read beside whatever else the engine is asked: a long history
   * takes it a moment. When it can't be read, what is known without it.
   */
  async readHistory(projectId: Id): Promise<History> {
    const p = await this.require(projectId);
    if (!this.stepsAt(p) || (p.head > 0 && !this.visits.get(filmOf(p.id))?.rows.size)) await this.learn(p, (await this.sideEngine("peaks", "waveform engine")?.catch(() => undefined)) ?? this.mcp).catch(() => {});
    return this.historyOf(this.open.get(projectId) ?? p);
  }

  /** What can be taken back and made again: the engine's word, and what the steps since the opening add to it. */
  private historyOf(p: Open): History {
    const s = this.stepsAt(p);
    const v = this.visits.get(filmOf(p.id));
    // The engine tells it of the whole film: in a scene only the steps say.
    if (sceneOf(p.id) !== null) {
      const last = s?.done.at(-1);
      return { canUndo: s ? !!last : p.head !== v?.floor, canRedo: !!s?.undone.length, ...(last?.label ? { undoLabel: last.label } : {}) };
    }
    const { undoLabel, ...h } = p.history;
    // Undo goes no further than the opening: it names nothing there, and says so when pressed.
    const start = s ? s.done.length === 0 : p.head === v?.floor;
    return { ...h, canRedo: h.canRedo || (!!s?.undone.length && v?.idle !== p.head), ...(undoLabel && !start ? { undoLabel } : {}) };
  }

  /** Commits `ops`, without those that ask for what is so already. Null when that is all of them. */
  private async commitRest(projectId: Id, p: Open, ops: EngineOp[], label: string | undefined, batch: string): Promise<EditResult | null> {
    let rest = ops;
    while (rest.length) {
      try {
        return await this.commit(projectId, p, rest, label, batch);
      } catch (e) {
        if (!(e instanceof EngineError) || e.code !== "invalid_op" || !/\bchanges nothing\b/.test(e.message)) throw e;
        const at = /^ops\[(\d+)\]/.exec(e.message)?.[1];
        rest = at === undefined ? [] : rest.filter((_, i) => i !== Number(at));
      }
    }
    return null;
  }

  /**
   * One new step that makes everything as it was at `revision`; what came after it stays in the history, and one undo
   * takes the step back. Null when it is all like that already.
   */
  private async restore(projectId: Id, p: Open, asked: number, batch: string): Promise<EditResult | null> {
    const revision = this.ownStep(p, asked);
    let r: Pick<EngineUndo, "revision" | "state_hash">;
    try {
      r = await this.mcp.callTool<Pick<EngineUndo, "revision" | "state_hash">>("edit_undo", { project: p.rel, ...onBranch(p.id), expected_revision: p.head, to: revision, batch_id: batch });
    } catch (e) {
      if (e instanceof EngineError && e.code === "invalid_op" && /\bchanges nothing\b/.test(e.message)) return null;
      throw e;
    }
    // From 0.49.0 on that is no refusal: the revision is the one there was.
    if (r.revision === p.head) return null;
    const rows = this.visits.get(filmOf(p.id))?.rows ?? new Map<number, Row>();
    const then = filmAt(rows, revision).edits;
    const tookOut = [...filmAt(rows, p.head).edits].some((e) => !then.has(e) && rows.get(e)?.restores === undefined);
    this.note(projectId, { revision: r.revision, parent: p.head, kind: "edit", label: null, batch_id: batch, restores: revision, state_hash: r.state_hash });
    const fps = p.seq.fps;
    await this.refresh(projectId, p);
    return { ...(await this.result(p, fps)), wentBack: { to: stepName(revision, rows.get(revision)), tookOut } };
  }

  /** A step of this version's own history that left the film as `revision` did: that is another version's where this one was made like it. */
  private ownStep(p: Open, revision: number): number {
    const rows = this.visits.get(filmOf(p.id))?.rows;
    const line: number[] = [];
    for (let at: number | null | undefined = p.head; at != null; at = rows?.get(at)?.parent) line.push(at);
    return line.includes(revision) ? revision : (line.find((at) => rows?.get(at)?.restores === revision) ?? revision);
  }

  goTo(projectId: Id, revision: number): Promise<EditResult | null> {
    return this.inOrder(async () => {
      const p = await this.require(projectId);
      if (this.historyOf(p).canRedo) await this.steps(p).catch(() => null);
      // Redo makes the step of the newest undo again. Only when that is this very one is it the same as going there.
      if (p.history.canRedo && nextRedo(this.visits.get(filmOf(p.id))!.rows, p.head)?.edit === revision) {
        const from = p.head;
        const r = await this.redoNow(projectId);
        const now = this.open.get(projectId) ?? p;
        // With all of a request made again it is further on: it goes back from there.
        if (r && now.head > from + 1) return (await this.restore(projectId, now, revision, this.newId())) ?? { ...r, redone: true };
        if (r) return { ...r, redone: true };
      }
      return this.restore(projectId, p, revision, this.newId());
    });
  }

  /** A page of the project's steps, the newest first. Read beside whatever else the engine is asked: an old one takes it a moment. */
  async historyPage(projectId: Id, before?: number): Promise<HistoryPage> {
    const p = await this.require(projectId);
    const mcp = (await this.sideEngine("peaks", "waveform engine")?.catch(() => undefined)) ?? this.mcp;
    const page = await mcp.callTool<{ steps?: EngineStep[]; next?: number }>("history_list", { project: p.rel, ...onBranch(p.id), limit: HISTORY_PAGE, ...(before === undefined ? {} : { before }) });
    const title = (name: string) => titleOf(name, this.branches.get(p.rel)?.find((b) => b.name === name)?.title);
    return { rows: (page.steps ?? []).map(historyRow).map((r) => (r.like === undefined ? r : { ...r, like: title(r.like) })), ...(page.next === undefined ? {} : { next: page.next }) };
  }

  /**
   * A group's steps made again, the first made first. One that went back decides all before it, and only the engine
   * makes such a step: the last of those is made by itself, then the rest as one step. Null when all is so already.
   */
  private async makeAgain(projectId: Id, p: Open, ops: ReadonlyMap<number, EngineOp[]>, again: readonly Step[], label: string, by: number): Promise<EditResult | null> {
    const i = again.findLastIndex((s) => s.restores !== undefined);
    const rest = again.slice(i + 1);
    const went = i < 0 ? null : await this.restore(projectId, p, again[i]!.restores!, batchId.back(by, this.newId(), rest.length ? i + 1 : undefined));
    try {
      const r = await this.commitRest(projectId, p, opsOf(ops, rest), label, batchId.back(by, this.newId()));
      return r && went ? { ...r, wentBack: { ...went.wentBack!, then: rest.length } } : (r ?? went);
    } catch (e) {
      // What is made stays made, and is shown; the rest can still be brought back.
      if (went && e instanceof EngineError && e.code === "invalid_op") return { ...went, brought: i === 0 ? "one step" : `${i + 1} steps` };
      throw e;
    }
  }

  /**
   * What was undone and is out of Redo's reach, made again as one step: the last that still fits. Null when there is
   * nothing left to bring back. `keep`: only what leaves every later edit in the film.
   */
  bringBack(projectId: Id, keep = false): Promise<EditResult | null> {
    return this.inOrder(async () => {
      const p = await this.require(projectId);
      const ops = await this.learn(p);
      const now = this.stepsAt(p);
      if (!now) return null;
      if (keep) now.lost = now.lost.filter(keepsLater);
      let first: unknown = null;
      const bring = async ({ by, steps }: Lost): Promise<EditResult | null> => {
        const again = [...steps].reverse();
        const names = again.flatMap((s) => s.label ?? []);
        try {
          const name = again.length === 1 ? names[0] : undefined;
          const r = await this.makeAgain(projectId, p, ops, again, name ?? `Bring back ${again.length} steps`, by);
          return r && { ...r, brought: r.brought ?? (name ? `\u201c${name}\u201d` : again.length === 1 ? "one step" : `${again.length} steps`) };
        } catch (e) {
          // Something changed since stands in its way: it stays, and the ones before it may fit.
          if (!(e instanceof EngineError) || e.code !== "invalid_op") throw e;
          first ??= e;
          return null;
        }
      };
      // The edit that put them out of reach has itself been undone, as asked: all is as it was then, and they fit.
      const top = now.undone.at(-1);
      const cleared = top && now.lost.find((g) => g.by === top.root);
      const v = this.visits.get(filmOf(p.id))!;
      const refused = v.refused;
      v.refused = false;
      const got = cleared && (await bring(cleared));
      if (got) return got;
      // Never what the person has just undone to make room for it.
      const redone = !refused && now.undone.length ? await this.redoNow(projectId) : null;
      if (redone) return redone;
      for (const group of now.lost.reverse()) {
        const back = group === cleared ? null : await bring(group);
        if (back) return back;
      }
      v.refused = !!first;
      if (first) throw first;
      return null;
    });
  }

  /** Undoes the newest edit not yet undone, whoever made it, as a new revision. Null at the state the project was opened in. */
  undo(projectId: Id): Promise<EditResult | null> {
    return this.inOrder(() => this.undoNow(projectId));
  }

  private async undoNow(projectId: Id): Promise<EditResult | null> {
    const p = await this.require(projectId);
    // Not to be read just now: the engine still undoes, and says how far back that went.
    const known = await this.steps(p).catch(() => null);
    const step = known?.done.at(-1);
    const { floor } = this.visits.get(filmOf(p.id))!;
    if (known ? !step : p.head === floor) return null;
    let undo: EngineUndo;
    try {
      undo = await this.mcp.callTool<EngineUndo>("edit_undo", { project: p.rel, ...onBranch(p.id), ...inScene(p.id), expected_revision: p.head });
    } catch (e) {
      if (e instanceof EngineError && e.code === "nothing_to_undo") {
        // No refresh: that would move the head past a timeline the UI hasn't shown.
        p.history = { canUndo: false, canRedo: p.history.canRedo };
        return null;
      }
      throw e;
    }
    this.note(projectId, { revision: undo.revision, parent: p.head, kind: "undo", undoes: undo.undone_revision, state_hash: undo.state_hash });
    if (!step && undo.undone_revision <= floor) {
      // Further than the opening: it is made again at once.
      p.head = undo.revision;
      p.history = { canUndo: true, canRedo: true };
      await this.redoNow(projectId);
      return null;
    }
    const layers = p.layers;
    const moved = p.trackMoves.get(undo.undone_revision);
    const fps = p.seq.fps;
    await this.refresh(projectId, p, moved && new Map([...moved].map(([from, to]) => [to, from])));
    const gone = layers.filter((id) => !p.layers.includes(id)).length;
    return { ...(await this.result(p, fps)), undone: { ...(step?.label ? { label: step.label } : {}), agent: !!step?.agent, ...(gone ? { layers: gone } : {}) } };
  }

  /** Makes again the edit the newest undo took back, as a new revision (contract 0.12.0). */
  redo(projectId: Id): Promise<EditResult | null> {
    return this.inOrder(() => this.redoNow(projectId));
  }

  private async redoNow(projectId: Id): Promise<EditResult | null> {
    const p = await this.require(projectId);
    if (!p.history.canRedo && sceneOf(p.id) === null) {
      // The engine's redo ended with a setting of an empty track. The next step is made again here; one that would
      // change nothing, as that setting made again, is passed over.
      const undone = (await this.steps(p))?.undone ?? [];
      const ops = undone.length ? await this.learn(p) : new Map<number, EngineOp[]>();
      for (const step of undone.reverse()) {
        const mark = batchId.again(step.root, this.newId());
        const r = step.restores === undefined ? await this.commitRest(projectId, p, opsOf(ops, [step]), step.label, mark) : await this.restore(projectId, p, step.restores, mark);
        if (r) return r;
      }
      this.visits.get(filmOf(p.id))!.idle = p.head;
      if (undone.length) return null;
    }
    let redo: EngineRedo;
    try {
      redo = await this.mcp.callTool<EngineRedo>("edit_redo", { project: p.rel, ...onBranch(p.id), ...inScene(p.id), expected_revision: p.head });
    } catch (e) {
      if (e instanceof EngineError && e.code === "nothing_to_redo") {
        p.history = { ...p.history, canRedo: false };
        return null;
      }
      throw e;
    }
    const several = (redo.redone?.length ?? 0) > 1;
    if (several) await this.learn(p).catch(() => {});
    else {
      const own = this.lineOf(p);
      const undo = own ? nextRedo(own.rows, own.head)?.undo : undefined;
      this.note(projectId, { revision: redo.revision, parent: p.head, kind: "redo", redoes: undo ?? null, state_hash: redo.state_hash });
    }
    const fps = p.seq.fps;
    const moves = several ? undefined : p.trackMoves.get(redo.redone_revision);
    if (moves) p.trackMoves.set(redo.revision, moves);
    await this.refresh(projectId, p, moves);
    return this.result(p, fps);
  }

  /**
   * Undo and redo state as of the timeline the client last handed out: taken
   * from the same project_status read, never a fresh one. A fresh read would
   * move the cached head past a sequence the UI hasn't shown, and the next
   * edit would then land on a change the user never saw without stale_revision.
   */
  async historyState(projectId: Id): Promise<History> {
    return this.historyOf(await this.require(projectId));
  }

  /**
   * Whether the project moved past the head last handed out. Watched (0.17): from the notices, with no read.
   * Otherwise one project_status read. Either way what this client holds is untouched.
   */
  async changedElsewhere(projectId: Id): Promise<boolean> {
    const p = this.open.get(projectId);
    if (!p) return false;
    const w = this.watches.get(projectId);
    if (w?.live) {
      // An import makes no step, so its notice can't say whose it was: this app knows its own by what it linked. All go
      // or all stay, for the last one about a file counts.
      const own = this.linkedIn(p.rel);
      const theirs = w.media.filter((n) => n.removed.some((hash) => !this.takenBack.has(hash)) || n.added.some((m) => !own.get(m.hash)?.includes(m.path)));
      if (!this.linking) {
        if (!theirs.length) {
          w.media = [];
          for (const [hash, paths] of own) own.set(hash, paths.slice(-1));
        }
        // Linked elsewhere since: back where this app had it would be news too.
        for (const n of theirs) for (const m of n.added) own.delete(m.hash);
      }
      return w.reload || (!this.linking && w.media.length > 0) || (w.notice !== undefined && w.notice.revision > p.head);
    }
    const status = await this.ask(p.id);
    return status.head_revision !== p.head || status.state_hash !== p.hash;
  }

  broughtBy(projectId: Id): BroughtStep[] | undefined {
    return this.brought.get(projectId);
  }

  private readonly brought = new Map<Id, BroughtStep[] | undefined>();
  /** The same from the project's history: one more read, only for steps that no notice of their own told of. */
  private async toldBy({ id }: Project, from: number, to: number): Promise<BroughtStep[] | undefined> {
    if (to - from > HISTORY_PAGE) return undefined;
    // The film is shown either way: who changed it is only said beside it.
    const page = await this.mcp.callTool<{ steps?: EngineStep[] }>("history_list", { project: fileOf(id), ...onBranch(id), limit: to - from, before: to + 1 }).catch(() => undefined);
    const steps = (page?.steps ?? []).filter((s) => s.revision > from);
    // All of them: from the one shown now back to the one shown before.
    if (steps[0]?.revision !== to || !((steps.at(-1)!.parent ?? to) <= from) || !steps.every((s) => s.author)) return undefined;
    return steps.filter((s) => s.author !== PERSON).map((s) => {
      const [scene, another] = s.changes?.sequences ?? [];
      return { revision: s.revision, author: s.author!, ...(scene !== undefined && another === undefined ? { scene } : {}) };
    });
  }

  /** Who made the steps after `from` up to `to`, from the notices of them. Known only when those leave no gap. */
  private madeBy(w: Watch | undefined, from: number, to: number): BroughtStep[] | undefined {
    if (!w?.live) return undefined;
    const steps: BroughtStep[] = [];
    let at = to;
    while (at > from) {
      const n = w.seen.find((s) => s.revision === at);
      // Commits that came close together, or in one call as an undo of a whole request, are one notice, which names only the newest's maker: toldBy.
      if (!n || n.previous_revision !== at - 1 || (!n.own && !n.author)) return undefined;
      if (!n.own) steps.push({ revision: at, author: n.author! });
      at = n.previous_revision;
    }
    return steps;
  }

  /* ------------------------------------------------------------ export */

  exportPath(projectId: Id): string {
    return `${EXPORTS_DIR}/${exportFileName(projectId)}`;
  }

  /**
   * Render the whole timeline to an MP4 (H.264 and AAC) with render_range, at the revision shown when Export was
   * pressed: edits made while it renders aren't in it. `output` is relative to the workspace root; its folder
   * must exist (the engine creates none) and an existing file is refused, not replaced. The engine writes a
   * temporary file and renames it at the end, so `output` never holds part of a render.
   *
   * With `exportEngine`, it renders in an engine of its own, so this client's engine keeps answering edits, and
   * `signal` cancels it (contract 0.20.0: notifications/cancelled; the engine leaves no file). An engine that
   * doesn't stop within `cancelGraceMs` is stopped by force and its temporary files deleted. Without, it renders
   * here and every other call waits for it. `onProgress` gets the engine's percent and stage as it goes.
   */
  async exportVideo(
    projectId: Id,
    {
      name,
      output = `${EXPORTS_DIR}/${exportFileNameFor(projectId, name)}`,
      quality,
      fast,
      signal,
      onProgress,
    }: { name?: string; output?: string; quality?: ExportQuality; fast?: boolean; signal?: AbortSignal; onProgress?: (p: Progress) => void } = {},
  ): Promise<ExportResult> {
    const p = await this.require(projectId);
    if (sequenceDuration(p.seq) === 0) throw new EngineError("invalid_request", "There’s nothing on the timeline to export yet.");
    const revision = p.head;
    // A missing original is named before anything starts, as Media names it.
    for (const hash of this.filesOf(p)) {
      const m = p.media.get(hash);
      if (!m) continue;
      // Not "missing": the engine would refuse it as not found, though it is there (it's outside this app's root).
      if (outsideWorkspace(this.root, m.path)) throw EngineError.own("media", `${m.name} can’t be exported. ${exportOutsideRoot(stripVerbatim(this.root))}`);
      if (!this.options.mediaPresent) continue;
      const abs = mediaPath(this.root, m.path);
      const disk = await this.onDisk(m);
      if (disk === "other") throw EngineError.own("media", `${m.name} can’t be exported: another file has taken its place at ${abs}. Put the original back, or import the new one.`);
      if (disk === "missing") throw EngineError.own("media", `${m.name} is missing, so it can’t be exported. Put it back at ${abs}, or import it again from its new place.`);
    }
    const seconds = sequenceDuration(p.seq) / p.seq.fps;
    const started = this.now();
    // The person started it and sees how far it is: it takes as long as it takes. The limit is for agents.
    const args = { project: p.rel, output, revision, overwrite: false, minutes: 0, ...(quality ? { quality } : {}), ...(fast ? { fast } : {}) };
    // A render can take a while; a timeout here doesn't stop the engine, so be generous.
    const timeout = Math.min(4 * 3600_000, Math.max(10 * 60_000, seconds * 30_000));
    const call = { timeoutMs: timeout, ...(onProgress ? { onProgress } : {}), ...(signal ? { signal } : {}) };
    const r = await this.noted(`export of ${sequenceDuration(p.seq)} frames at ${p.seq.frame.width} x ${p.seq.frame.height}`, () =>
      this.options.exportEngine
        ? this.exportApart<EngineRangeRender>(this.options.exportEngine, "render_range", args, call, output)
        : this.mcp.callTool<EngineRangeRender>("render_range", args, call),
    );
    if (r.fast === false) this.fastAt.clear();
    const fps = parseTime(r.frame_rate);
    const frames = r.end_frame - r.first_frame;
    return {
      path: stripVerbatim(r.path),
      fileName: basename(output),
      relativePath: output,
      frames,
      seconds: (frames * Number(fps.d)) / Number(fps.n),
      width: r.width,
      height: r.height,
      elapsedMs: this.now() - started,
      warnings: r.warnings ?? [],
      ...(r.fast === undefined ? {} : { fast: r.fast }),
    };
  }

  /** Sizes the graphics card has shown that it can encode, until an export finds otherwise. */
  private readonly fastAt = new Set<string>();

  /** Whether the graphics card can encode this project's export: the engine gives it a few frames. An older engine can't say. */
  async canExportFast(projectId: Id): Promise<boolean> {
    const p = await this.require(projectId);
    const { width, height } = p.seq.frame;
    const size = `${width}x${height}@${p.seq.fps}`;
    if (this.fastAt.has(size)) return true;
    const works = await this.mcp.callTool<{ works: boolean }>("fast_check", { project: p.rel }).then((r) => r.works, () => false);
    if (works) this.fastAt.add(size);
    return works;
  }

  /** How big an Editable project copy would be: every original it takes along. */
  async projectCopySize(projectId: Id): Promise<number> {
    const p = await this.require(projectId);
    return [...p.media.values()].reduce((n, m) => n + m.bytes, 0);
  }

  /**
   * An Editable project copy (contract 0.37.0, project_export): a new folder in exports/ with the project file, its
   * whole history, and media/ with every original. It runs in an engine of its own as a video export does, so edits
   * go on and `signal` cancels it; the folder appears only once it's complete. An existing folder is refused, never
   * replaced. Originals it needs that are missing or changed are listed on the error as `originals`.
   */
  async exportProject(projectId: Id, folderName: string, { signal, onProgress }: { signal?: AbortSignal; onProgress?: (p: Progress) => void } = {}): Promise<ProjectCopyResult> {
    const p = await this.require(projectId);
    if ([...p.media.values()].some((m) => this.unlooked(p, m))) throw EngineError.own("media", "The copy needs every file this project uses. Allow the ones outside its folder in Media first.");
    const output = `${EXPORTS_DIR}/${folderName}`;
    const args = { project: p.rel, output };
    // As slow as a USB stick's 5 MB/s; a timeout only guards against a stuck engine.
    const timeoutMs = Math.max(10 * 60_000, (await this.projectCopySize(projectId)) / 5_000);
    const call = { timeoutMs, ...(onProgress ? { onProgress } : {}), ...(signal ? { signal } : {}) };
    try {
      const r = await this.noted("editable copy", () =>
        this.options.exportEngine
          ? this.exportApart<EngineProjectExport>(this.options.exportEngine, "project_export", args, call, output)
          : this.mcp.callTool<EngineProjectExport>("project_export", args, call),
      );
      return { path: stripVerbatim(r.path), bytes: r.bytes, ...(r.left_out.length ? { leftOut: r.left_out.map((m) => m.name) } : {}) };
    } catch (e) {
      if (!(e instanceof EngineError)) throw e;
      if (e.code === "not_found") {
        const originals = lackingOriginals(e.message).filter((o) => p.media.has(o.assetId));
        if (originals.length) e.originals = originals;
      }
      // The name is one folder in exports/, so the only way out of the workspace is exports/ itself being a link.
      if (e.code === "unsafe_path" && !/already exists|does not exist/.test(e.message)) throw EngineError.own("unsafe_path", "The exports folder leads outside the workspace, so the copy can’t go there.");
      throw e;
    }
  }

  /** `run`, with its start and end in the app's log, how long it took and, when it failed, the code alone. */
  private async noted<T>(what: string, run: () => Promise<T>): Promise<T> {
    const from = this.now();
    const took = () => `${((this.now() - from) / 1000).toFixed(1)} s`;
    note(`${what} started`);
    try {
      const done = await run();
      note(`${what} done in ${took()}`);
      return done;
    } catch (e) {
      const code = e instanceof EngineError ? e.code : "no code";
      note(code === "cancelled" ? `${what} cancelled after ${took()}` : `${what} failed after ${took()}: ${code}`);
      throw e;
    }
  }

  /** One export call in an engine started for it, closed when it ends; `signal` stops it and deletes its scraps. */
  private async exportApart<T>(start: () => Promise<LineTransport>, tool: "render_range" | "project_export", args: { project: string; output: string; revision?: number; overwrite?: boolean }, call: CallOptions, output: string): Promise<T> {
    const { signal } = call;
    const cancelled = () => new EngineError("cancelled", "Export cancelled. Nothing was saved.");
    if (signal?.aborted) throw cancelled();
    const mcp = new McpClient(await start(), { clientName: "tomada-desktop-export", ...(this.options.timeoutMs === undefined ? {} : { timeoutMs: this.options.timeoutMs }) });
    // Cancel asks the engine first (callTool sends notifications/cancelled); one that doesn't answer is stopped.
    let force: ReturnType<typeof setTimeout> | undefined;
    const stop = () => {
      force = setTimeout(() => mcp.close(), this.options.cancelGraceMs ?? 2000);
    };
    signal?.addEventListener("abort", stop, { once: true });
    try {
      const info = await mcp.initialize();
      if (info.contract !== ENGINE_CONTRACT) throw new EngineError("unsupported", `The export engine reports contract ${info.contract ?? "none"}, not ${ENGINE_CONTRACT}.`);
      if (signal?.aborted) throw cancelled();
      return await mcp.callTool<T>(tool, args, call);
    } catch (e) {
      // Cancelled, timed out or crashed: a stopped engine never renamed its temporary file into place, nor removed
      // it. Once it has exited (Windows keeps an open file), delete it.
      mcp.close();
      await Promise.race([mcp.exitedPromise, new Promise((r) => setTimeout(r, 10_000))]);
      await this.options.removeExportScraps?.(output).catch(() => {});
      if (signal?.aborted) throw cancelled();
      if (e instanceof EngineError && e.code === "timeout") throw new EngineError("timeout", "The export took too long and was stopped. Nothing was saved.");
      throw e;
    } finally {
      clearTimeout(force);
      signal?.removeEventListener("abort", stop);
      mcp.close();
    }
  }

  /* ------------------------------------------------------------- agent */

  async agentConnection(_projectId?: Id): Promise<AgentConnection> {
    return { status: "disconnected", models: [] };
  }

  /** The desktop app runs the agent host (DesktopEngineClient); an engine on its own has none. */
  async sendAgentMessage(_projectId: Id, _chatId: Id, _message: ChatMessage, _model: { id: string; effort?: string }, _onEvent: (e: ProviderEvent) => void): Promise<AgentSendResult> {
    return { delivered: false, reason: "Not sent. No agent runs here. Agents can edit this project over MCP; the app shows their changes." };
  }

  /* ----------------------------------------------------------- private */

  /** New projects go in the workspace root, the folder the engine was started with. */
  get defaultFolder(): string {
    return this.root;
  }

  private folderInRoot(folder: string): string {
    const f = folder.trim();
    if (!f || f === ".") return "";
    // "~" is a shell shorthand the engine doesn't expand; it would name a folder called "~".
    if (f === "~" || /^~[\\/]/.test(f)) throw new EngineError("unsafe_path", `Choose a folder inside the workspace (${this.root}).`);
    if (!isAbsolute(f)) {
      const rel = normalize(f);
      if (rel.split("/").includes("..")) throw new EngineError("unsafe_path", `Choose a folder inside the workspace (${this.root}).`);
      return rel;
    }
    const rel = relativeTo(this.root, f);
    if (rel === null) throw new EngineError("unsafe_path", `Projects live inside the workspace (${this.root}). Choose a folder there.`);
    return rel;
  }

  private async require(projectId: Id): Promise<Open> {
    const p = this.open.get(projectId);
    if (p) return this.caughtUp(p);
    await this.openProject(projectId);
    return this.open.get(projectId)!;
  }

  /** `moves`: the tracks this client knows moved since the last read (its own move, undo or redo). */
  private async refresh(projectId: Id, p: Open, moves?: Map<Id, Id>) {
    const status = await this.ask(p.id);
    this.keep(p.id, status);
    this.apply(projectId, p, seenFrom(p.id, status), moves);
  }

  /**
   * All there is of a film, now. Of a long one that is megabytes, nearly all of it in scenes that are as they were: with
   * those at hand from the last answer only the open scene is asked for, and then what else has another hash. One that
   * is listed and wasn't sent is still there.
   */
  private async ask(id: Id): Promise<EngineStatus> {
    const call = (scenes?: Id[]) => this.mcp.callTool<EngineStatus>("project_status", { project: fileOf(id), detail: "full", ...onBranch(id), ...(scenes ? { scenes } : {}) });
    const last = this.whole.get(filmOf(id));
    if (!last?.scenes?.length) return call();
    const here = last.scenes.filter((s) => s.id === sceneOf(id)).map((s) => s.id);
    let now: EngineStatus;
    try {
      now = await call(here);
    } catch (e) {
      // The open scene is gone, or an older engine doesn't know the question: the whole answer says it as ever.
      if (e instanceof EngineError) return call();
      throw e;
    }
    const at = new Map([...sent(last), ...sent(now)]);
    const lacks = (now.scenes ?? []).filter((m) => !at.has(markOf(m))).map((m) => m.id);
    if (lacks.length) {
      const more = await call(lacks);
      // Something came in between the two: they are of different films.
      if (more.state_hash !== now.state_hash) return call();
      for (const [mark, s] of sent(more)) at.set(mark, s);
    }
    const sequences = (now.scenes ?? []).map((m) => at.get(markOf(m))!);
    const { sequences: _some, ...state } = now.state;
    return { ...now, state: { ...state, ...(sequences.length ? { sequences } : {}) } };
  }

  /** The newest whole answer about each film: what its scenes, and the film around them, are opened from. */
  private readonly whole = new Map<Id, EngineStatus>();
  private keep(id: Id, status: EngineStatus): void {
    this.whole.set(filmOf(id), status);
  }
  /** That answer, while nothing came since that it lacks: the film is watched, and no news is waiting. */
  private fresh(id: Id): EngineStatus | undefined {
    const status = this.whole.get(filmOf(id));
    const watched = status && [...this.watches].some(([of, w]) => filmOf(of) === filmOf(id) && w.live && !w.reload && !w.notice && !w.media.length && this.open.get(of)?.head === status.head_revision);
    return watched ? status : undefined;
  }
  /** What is open of the same film, brought to the newest answer: an edit in a scene moves the film's head as well. */
  private caughtUp(p: Open): Open {
    const status = this.whole.get(filmOf(p.id));
    if (status && status.head_revision > p.head) this.apply(p.id, p, seenFrom(p.id, status));
    return p;
  }

  private apply(projectId: Id, p: Open, status: EngineStatus, moves?: Map<Id, Id>) {
    const timeline = status.state.timeline!;
    const moved = p.head !== status.head_revision;
    p.head = status.head_revision;
    p.hash = status.state_hash;
    if (moved && projectId === this.shown) this.reportShown(this.shownProject());
    if (status.branches) this.branches.set(p.rel, status.branches);
    const own = status.branches?.find((b) => b.name === p.branch);
    p.history = { canUndo: own?.can_undo ?? false, canRedo: own?.can_redo ?? false, ...(own?.undo_label ? { undoLabel: own.undo_label } : {}) };
    p.media = new Map(status.media.map((m) => [m.hash, m]));
    // Another place now, or gone, by someone else's hand or in another film at this path: no longer this app's.
    const linked = this.linkedIn(p.rel);
    for (const [hash, paths] of linked) if (p.media.get(hash)?.path !== paths.at(-1)) linked.delete(hash);
    this.followMoves(p, timeline, moves);
    p.timeline = timeline;
    p.canvas = status.state.canvas;
    p.state = { ...status.state };
    p.graphs = status.graphs;
    p.name = status.state.name;
    p.layers = (status.state.layers ?? []).map((l) => l.id);
    // A rate change (0.24 set_timeline_rates) moves no time; the frames every clip is shown on follow the new rate.
    p.fps = parseTime(timeline.frame_rate);
    this.rebuild(p);
  }

  /**
   * Tracks that traded places (22H move_track, its undo or redo, an agent's): the settings this client holds go with
   * them. `known`: the exact moves, when this client made them; otherwise a guess from the clips.
   */
  private followMoves(p: Open, next: EngineTimeline, known?: Map<Id, Id>) {
    const local = this.localTracks.get(p.id);
    if (!p.timeline || !local?.size) return;
    const moves = known ?? trackMoves(p.timeline.clips, next.clips);
    if (moves.size) this.localTracks.set(p.id, new Map([...local].map(([id, v]) => [moves.get(id) ?? id, v])));
  }

  /** The UI's view of `p.timeline`. */
  private rebuild(p: Open) {
    p.clips = new Map(p.timeline.clips.map((c) => [c.id, c]));
    p.storedSolo = storedSolos(p.timeline);
    const end = graphicsEnd(p.state.layers, p.fps);
    const ends = pictureEnd(p.timeline.clips, p.state.layers, p.fps);
    p.seq = { ...withLocalTracks(toSequence(p.timeline, p.canvas, p.fps, p.name), this.localTracks.get(p.id), p.storedSolo, this.keepsState), ...(end ? { graphicsEnd: end } : {}), ...(ends !== undefined ? { pictureEnd: ends } : {}) };
    const groups = layerGroupsOf(p.state.layer_groups as EngineLayerGroup[] | undefined, p.fps);
    const layers = layersOf(p.state.layers, p.fps, sequenceDuration(p.seq), groups, p.graphs);
    if (layers.length) p.seq.layers = layers;
    if (groups.length) p.seq.layerGroups = groups;
    const moments = momentsOf(p.state.moments as EngineMoment[] | undefined, p.fps, (clip) => {
      const c = p.seq.clips.find((x) => x.id === clip);
      if (c?.made) return c.made.asset.name;
      const path = p.media.get(p.clips.get(clip)?.media ?? "")?.path;
      return path && basename(path);
    });
    if (moments.length) p.seq.moments = moments;
    p.seq = markParts(withScenes(p.seq, ((p.state.sequences as EngineSequence[] | undefined) ?? []).map((s) => ({ id: s.id, name: s.name, stamp: stampOf(s), ...factsOf(s, p.fps) }))));
    for (const { id, assetId, made } of p.seq.clips) {
      const [url, c] = [made?.asset.url, p.clips.get(id)];
      if (url && c && this.isMade(p, c)) enginePeaks.set(url, () => this.mediaPeaks(p.rel, assetId, Number(url.split("/").at(-1))));
    }
  }

  /* ------------------------------------------------------ live refresh */

  /**
   * Be told when the project changes elsewhere (contract 0.17.0 project_watch): `changed` on each notice of another
   * client's commit or a media link, `ended` when the engine stops the watch by itself (poll instead). Then
   * openProject catches up with timeline_diff. Returns stop, which unwatches.
   */
  watchChanges(projectId: Id, changed: () => void, ended: () => void): () => void {
    const w: Watch = { changed, ended, live: false, media: [], reload: false, seen: [] };
    this.watches.set(projectId, w);
    const mine = () => this.watches.get(projectId) === w;
    const p = this.open.get(projectId);
    const started = p
      ? this.mcp.callTool<{ revision: number; state_hash?: string }>("project_watch", { project: p.rel, ...onBranch(p.id), branches: true }).then((r) => {
          if (!mine()) return true;
          w.live = true;
          // A commit between the last read and the watch has no notice of its own.
          if (r.revision !== p.head || (r.state_hash && r.state_hash !== p.hash)) {
            w.reload = true;
            changed();
          }
          return true;
        })
      : Promise.resolve(false);
    void started.then(
      (ok) => !ok && mine() && this.endWatch(projectId),
      () => mine() && this.endWatch(projectId),
    );
    return () => {
      if (!mine()) return;
      this.watches.delete(projectId);
      // The engine keeps one watch per project: one started again meanwhile must not be ended by this late unwatch.
      void started.then((ok) => (ok && ![...this.watches.keys()].some((id) => fileOf(id) === p!.rel) ? this.mcp.callTool("project_unwatch", { project: p!.rel }) : null)).catch(() => {});
    };
  }

  private endWatch(projectId: Id) {
    const w = this.watches.get(projectId);
    this.watches.delete(projectId);
    w?.ended();
  }

  private notified(method: string, params: unknown) {
    const { project, branch } = (params ?? {}) as { project?: unknown; branch?: unknown };
    // Another film in its place need not have the version that is shown: its notice is for whichever is.
    const id = typeof project === "string" ? this.watchedAt(project, (params as RevisionNotice).replaced ? undefined : branch) : undefined;
    const w = id === undefined ? undefined : this.watches.get(id);
    if (!w || id === undefined) return;
    if (method === "notifications/tomada/revision") {
      const n = params as RevisionNotice;
      if (n.replaced) {
        Object.assign(w, { reload: true, replaced: true, notice: undefined, media: [], seen: [] });
        w.changed();
        return;
      }
      w.seen.push(n);
      if (n.own) return; // this app's own edit, applied when it was made
      w.notice = n;
    } else if (method === "notifications/tomada/media") {
      w.media.push(params as MediaNotice);
    } else if (method === "notifications/tomada/branches") {
      this.branchMoved(this.open.get(id)?.rel ?? fileOf(id), params as BranchNotice);
      return;
    } else if (method === "notifications/tomada/watch_ended") {
      // It is the file that can't be read any more, whichever version was watched.
      for (const w of [...this.watches.keys()]) if (fileOf(w) === fileOf(id)) this.endWatch(w);
      return;
    } else return;
    w.changed();
  }

  /** The watched project a notice is about, by the path the engine echoes (as given, or resolved). One about another version of it is late. */
  private watchedAt(project: string, branch: unknown): Id | undefined {
    const abs = normalize(stripVerbatim(project));
    for (const id of this.watches.keys()) {
      const p = this.open.get(id);
      if (p && (project === p.rel || abs === normalize(joinRoot(this.root, p.rel))) && (typeof branch !== "string" || branch === p.branch)) return id;
    }
    return undefined;
  }

  /* ---------------------------------------------------------- versions */

  /** Every version of each file, as last heard. */
  private readonly branches = new Map<string, EngineBranch[]>();
  private readonly versionEars = new Set<(file: string, news: VersionNews) => void>();

  private branchMoved(rel: string, n: BranchNotice): void {
    const known = this.branches.get(rel) ?? [];
    const was = known.find((b) => b.name === n.name);
    const title = n.title === undefined ? was?.title : n.title;
    const moved = was?.tip !== n.tip;
    const now: EngineBranch = {
      ...(was ?? { can_undo: false, can_redo: false }),
      name: n.name,
      tip: n.tip,
      ...(n.origin === undefined ? {} : { origin: n.origin }),
      ...(title === undefined ? {} : { title }),
      ...(n.created ? { created: n.created } : {}),
      ...(n.changed ? { changed: n.changed } : moved && was ? { changed: { at: new Date(this.now()).toISOString(), ...(n.author ? { author: n.author } : {}) } } : {}),
    };
    this.branches.set(rel, was ? known.map((b) => (b === was ? now : b)) : [...known, now]);
    const author = was ? n.author : (n.created?.author ?? n.author);
    const news: VersionNews = { version: versionFrom(now), what: !was ? "made" : moved ? "changed" : "renamed", own: n.own || author === PERSON, ...(author ? { author } : {}) };
    for (const hear of this.versionEars) hear(rel, news);
  }

  versions(projectId: Id): FilmVersion[] {
    return (this.branches.get(fileOf(projectId)) ?? []).map(versionFrom);
  }

  /** `heard` for every version of this project's file that is made, renamed or changed, while the project is watched. */
  watchVersions(projectId: Id, heard: (news: VersionNews) => void): () => void {
    const ear = (file: string, news: VersionNews) => void (file === fileOf(projectId) && heard(news));
    this.versionEars.add(ear);
    return () => void this.versionEars.delete(ear);
  }

  /** A new version that begins as this one is shown, and its id. */
  createVersion(projectId: Id, title: string): Promise<Id> {
    return this.inOrder(async () => {
      const p = await this.require(projectId);
      const name = nameFor(title, this.versions(projectId).map((v) => v.name));
      const made = await this.mcp.callTool<EngineBranch>("branch_create", { project: p.rel, name, revision: p.head, title });
      this.heardOf(p.rel, { title, ...made });
      return versionId(projectId, made.name);
    });
  }

  async renameVersion(projectId: Id, title: string): Promise<void> {
    const [file, name] = [fileOf(projectId), versionOf(projectId)];
    await this.mcp.callTool("branch_title", { project: file, name, title });
    const was = this.branches.get(file)?.find((b) => b.name === name);
    if (was) this.heardOf(file, { ...was, title });
  }

  private heardOf(rel: string, branch: EngineBranch): void {
    const known = this.branches.get(rel) ?? [];
    this.branches.set(rel, known.some((b) => b.name === branch.name) ? known.map((b) => (b.name === branch.name ? { ...b, ...branch } : b)) : [...known, branch]);
  }

  /**
   * One new step on this version, which makes everything as it is in the version `name`. That one stays as it is, what this
   * one was stays in its history, and one undo takes the step back. Null when both are alike already.
   */
  useVersion(projectId: Id, name: string): Promise<EditResult | null> {
    return this.inOrder(async () => {
      const p = await this.require(projectId);
      const r = await this.mcp.callTool<Pick<EngineUndo, "revision" | "state_hash"> & { restored_revision: number }>("branch_to_main", { project: p.rel, name, expected_revision: p.head });
      if (r.revision === p.head) return null;
      this.note(projectId, { revision: r.revision, parent: p.head, kind: "edit", label: `Use “${titleOf(name, this.versions(projectId).find((v) => v.name === name)?.title)}” as the main version`, restores: r.restored_revision, state_hash: r.state_hash });
      const fps = p.seq.fps;
      await this.refresh(projectId, p);
      return this.result(p, fps);
    });
  }

  /**
   * Apply what the notices brought: the timeline from timeline_diff (from the head last applied to the newest
   * notice) and media from the media notices. Null when only a whole read will do (a reset, or another section
   * changed such as the canvas or the master level), and the caller reads project_status.
   */
  private async catchUp(p: Open, w: Watch): Promise<Project | null> {
    const notice = w.notice;
    const media = w.media;
    w.notice = undefined;
    w.media = [];
    // Revisions only grow (an undo adds one), so a notice at or below head is already applied.
    if (notice && notice.revision > p.head) {
      // ponytail: an engine without "moments" in `sections` changes them without a word. This line can go once none is in use.
      if ((p.state.moments as unknown[] | undefined)?.length) return null;
      const d = await this.mcp.callTool<TimelineDiff>("timeline_diff", { project: p.rel, from_revision: p.head, to_revision: notice.revision });
      if (d.reset || d.sections.length > 0 || d.sequences?.length) return null;
      const changed = new Map(d.clips.changed.map((c) => [c.id, c]));
      const removed = new Set(d.clips.removed);
      const tracks = new Map((p.timeline.audio_tracks ?? []).map((t) => [t.track, t]));
      for (const t of d.audio_tracks.removed) tracks.delete(t);
      for (const t of d.audio_tracks.changed) tracks.set(t.track, t);
      const { audio_tracks: _old, ...rest } = p.timeline;
      const audio = [...tracks.values()].sort((a, b) => a.track - b.track);
      const next: EngineTimeline = {
        ...rest,
        clips: [...p.timeline.clips.filter((c) => !removed.has(c.id)).map((c) => changed.get(c.id) ?? c), ...d.clips.added].sort(engineOrder),
        ...(audio.length ? { audio_tracks: audio } : {}),
      };
      this.whole.delete(p.id);
      this.followMoves(p, next);
      p.timeline = next;
      p.head = notice.revision;
      p.hash = notice.state_hash;
      p.history = { canUndo: notice.can_undo, canRedo: notice.can_redo, ...(notice.undo_label ? { undoLabel: notice.undo_label } : {}) };
      this.rebuild(p);
      if (p.id === this.shown) this.reportShown(this.shownProject());
    }
    for (const m of media) {
      for (const hash of m.removed) p.media.delete(hash);
      for (const added of m.added) p.media.set(added.hash, added);
    }
    return this.projectOf(p);
  }

  private async load(id: Id, status: EngineStatus, quick = false): Promise<Project> {
    const p = this.opening(id, status);
    this.open.set(id, p);
    // A scene has one history with its film, and Undo goes no further back in it.
    if (!this.visits.has(filmOf(id))) this.visits.set(filmOf(id), { floor: p.head, rows: new Map() });
    // A reload (an agent's edit, a stale edit) builds a new Open: the head it shows may have moved.
    if (id === this.shown) this.reportShown(this.shownProject());
    return this.projectOf(p, quick);
  }

  /** `id` as this answer has it. */
  private opening(id: Id, status: EngineStatus): Open {
    const timeline = status.state.timeline;
    if (!timeline) {
      throw new EngineError("unsupported", "This project has no video timeline (it was made without a frame rate), so the editor can’t open it.");
    }
    const fps = parseTime(timeline.frame_rate);
    const p: Open = {
      id,
      rel: fileOf(id),
      branch: versionOf(id),
      head: status.head_revision,
      hash: status.state_hash,
      fps,
      seq: undefined as unknown as Sequence,
      clips: new Map(),
      media: new Map(),
      storedSolo: new Set(),
      history: { canUndo: false, canRedo: false },
      opened: this.open.get(id)?.opened ?? this.open.get(fileOf(id))?.opened ?? new Set(),
      timeline,
      canvas: status.state.canvas,
      state: {},
      layers: [],
      // A reload keeps what this client knows of its own track moves, for their undo and redo.
      trackMoves: this.open.get(id)?.trackMoves ?? new Map(),
    };
    this.apply(id, p, status);
    return p;
  }

  private async projectOf(p: Open, quick = false): Promise<Project> {
    const rel = p.rel;
    const media = await this.assets(p, quick);
    return {
      id: p.id,
      name: p.name ?? basename(rel).replace(/\.toma$/i, ""),
      path: joinRoot(this.root, rel),
      // The engine reports no file times; this is when the app read it.
      modifiedAt: this.now(),
      media,
      folders: [],
      sequence: structuredClone(p.seq),
      ...(sceneOf(p.id) === null ? {} : { film: structuredClone(this.filmAround(p).seq) }),
    };
  }

  /** The film that the open scene `p` is in. */
  private filmAround(p: Open): Open {
    const id = filmOf(p.id);
    const o = this.open.get(id);
    if (o) return this.caughtUp(o);
    const film = this.opening(id, seenFrom(id, this.whole.get(id)!));
    this.open.set(id, film);
    return film;
  }

  /** A media file's sound as 1000 peak levels a second, read by the engine (0.26 media_peaks): the whole file, cached there. Of a sound that is made, the first `seconds`. */
  async mediaPeaks(rel: string, hash: string, seconds?: number): Promise<Peaks> {
    const mcp = await this.peaksMcp();
    const r = await mcp.callTool<EnginePeaks>("media_peaks", { project: rel, media: hash, ...(seconds ? { end_s: seconds } : {}) }, PEAKS_TIMEOUT_MS);
    if (seconds && r.duration_s) madeSeconds.set(hash, r.duration_s);
    if (!r.has_audio || !r.peaks) throw new EngineError("unsupported", r.note ?? "This file has no sound.");
    const bytes = Uint8Array.from(atob(r.peaks), (ch) => ch.charCodeAt(0));
    // Little-endian 16-bit, as every platform the app runs on stores them.
    const peak = new Int16Array(bytes.buffer, 0, bytes.length >> 1);
    return { rate: r.bins_per_second, peak, ...(r.source_start ? { start: toNumber(parseTime(r.source_start)) } : {}) };
  }

  /** The project's media as it is now, for files that were still being looked for. */
  async lookAgain(projectId: Id): Promise<MediaAsset[]> {
    return this.assets(await this.require(projectId));
  }

  /**
   * The media of the project `rel` that is found from this client's root, by hash, and whether that is all of it. Media
   * outside the root is left out: it is the same file for every root. This only reads; the project isn't opened.
   */
  async mediaFound(rel: string): Promise<{ found: Set<string>; maybe: Set<string>; all: boolean }> {
    const status = await this.mcp.callTool<EngineStatus>("project_status", { project: rel, detail: "full" });
    const inside = status.media.filter((m) => !outsideWorkspace(this.root, m.path));
    const there = await Promise.all(inside.map(async (m) => this.onDisk(m)));
    const those = (is: string | undefined) => inside.filter((_, i) => there[i] === is).map((m) => m.hash);
    const [found, maybe] = [new Set(those("there")), new Set([...those("unsure"), ...those(undefined)])];
    return { found, maybe, all: found.size + maybe.size === inside.length };
  }

  /** Whether media inside the root is where the project has it. Another file under its name isn't it: its size differs. "unsure": the host couldn't look. */
  private async onDisk(m: EngineMedia): Promise<"there" | "other" | "missing" | "unsure" | undefined> {
    const said = await this.options.mediaPresent?.(mediaPath(this.root, m.path));
    if (said === undefined) return undefined;
    if (typeof said === "boolean") return said ? "unsure" : "missing";
    return said === m.bytes ? "there" : "other";
  }

  /** Every asset of `p`. The host is asked once about all the media outside the root. */
  private async assets(p: Open, quick = false): Promise<MediaAsset[]> {
    const all = [...p.media.values()];
    if (quick) {
      // Nothing is looked at: a file inside is taken to be there, and one outside is still being looked for (and held).
      const looking = { state: "looking" as const, network: false };
      return Promise.all(all.map((m) => this.asset(m, p, outsideWorkspace(this.root, m.path) ? looking : undefined, true)));
    }
    const outside = all.filter((m) => outsideWorkspace(this.root, m.path));
    const paths = outside.map((m) => mediaPath(this.root, m.path));
    const said = outside.length ? await this.options.outsideMedia?.(joinRoot(this.root, p.rel), paths).catch(() => undefined) : undefined;
    const answers = new Map(outside.map((m, i) => [m.hash, said?.[i] ?? { state: "refused" as const, network: false }]));
    p.opened = new Set(outside.filter((m) => ["ready", "missing"].includes(answers.get(m.hash)!.state)).map((m) => m.path));
    return Promise.all(all.map((m) => this.asset(m, p, answers.get(m.hash))));
  }

  private async asset(m: EngineMedia, p: Open, answer?: OutsideMedia, quick = false): Promise<MediaAsset> {
    const fps = p.fps;
    let addedAt = this.addedAt.get(m.hash);
    if (addedAt === undefined) this.addedAt.set(m.hash, (addedAt = this.now()));
    const outside = outsideWorkspace(this.root, m.path);
    const disk = outside ? (answer?.state === "missing" ? "missing" : "there") : quick ? undefined : await this.onDisk(m);
    const present = disk === undefined ? undefined : disk === "there" || disk === "unsure";
    const asset = toMediaAsset(m, fps, {
      root: this.root,
      addedAt,
      ...(present === undefined ? {} : { present }),
      ...(disk === "other" ? { other: true as const } : {}),
      // Without a host to ask, there is nobody to allow it either.
      ...(outside && answer && this.options.outsideMedia ? { answer } : {}),
      ...(this.options.mediaUrl ? { mediaUrl: this.options.mediaUrl } : {}),
    });
    // The waveform reads its levels from the engine, at the file's full rate, instead of decoding the file in the UI.
    if (asset.url && asset.hasAudio) enginePeaks.set(asset.url, () => this.mediaPeaks(p.rel, m.hash));
    return asset;
  }

  private setLocal(projectId: Id, patch: Map<Id, LocalTrack>) {
    if (patch.size === 0) return;
    let local = this.localTracks.get(projectId);
    if (!local) this.localTracks.set(projectId, (local = new Map()));
    mergeLocal(local, patch);
  }

  private remember(project: Project) {
    const now = this.now();
    const rel = fileOf(project.id);
    const existing = this.recents.find((r) => r.id === rel);
    // Home has the film once, as its main version is.
    if (rel !== project.id) {
      if (existing) existing.openedAt = now;
      return;
    }
    const entry: RecentProject = {
      id: rel,
      name: project.name,
      folder: joinRoot(this.root, dirname(rel)),
      path: project.path,
      modifiedAt: project.modifiedAt,
      openedAt: now,
      duration: sequenceDuration(project.sequence),
      fps: project.sequence.fps,
      missing: false,
    };
    this.recents = [...this.recents.filter((r) => r !== existing), entry];
  }
}

/** The order project_status lists clips in: stream (video first), track, start, then id. */
function engineOrder(a: EngineClip, b: EngineClip): number {
  const [x, y] = [parseTime(a.start), parseTime(b.start)];
  const start = x.n * y.d - y.n * x.d; // denominators are positive
  return (a.stream === b.stream ? 0 : a.stream === "video" ? -1 : 1) || a.track - b.track || (start < 0n ? -1 : start > 0n ? 1 : 0) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
}
