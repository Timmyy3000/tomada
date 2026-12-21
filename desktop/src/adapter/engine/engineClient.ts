import type { EditOp } from "../../domain/edits";
import { sequenceDuration } from "../../domain/edits";
import type { AgentConnection, Id, MediaAsset, Project, RecentProject, Sequence } from "../../domain/types";
import type { AgentSendResult, Capability, EditResult, ExportResult, ImportResult, TomadaClient } from "../client";
import { mergeLocal, newPlan, outsideRoot, removeTrackUnsupported, storedSolos, toEngineOps, toMediaAsset, toSequence, UNSUPPORTED_EDITS, withLocalTracks, type LocalTrack } from "./mapping";
import { EngineError, McpClient, type ServerInfo } from "./mcp";
import { basename, dirname, isAbsolute, joinRoot, mediaPath, normalize, outsideWorkspace, relativeTo, stripVerbatim } from "./paths";
import { parseTime, type Rational } from "./time";
import type { LineTransport } from "./transport";
import type { EngineClip, EngineCommit, EngineMedia, EngineRangeRender, EngineStatus, EngineUndo } from "./wire";
import { EXPECTED_ENGINE_CONTRACT } from "../host/engineVersion";

/** The only engine contract this client speaks. */
/** The contract this app speaks: the one in engine-pin.json, so the pin is the only place to change it. */
export const ENGINE_CONTRACT: string = EXPECTED_ENGINE_CONTRACT;

/** Exports go in this folder of the workspace. */
export const EXPORTS_DIR = "exports";

/** "cuts/First cut.toma" -> "First cut.mp4", safe on every desktop OS. */
export function exportFileName(projectId: Id): string {
  const stem = basename(projectId)
    .replace(/\.toma$/i, "")
    .replace(/[<>:"/\\|?*\u0000-\u001f]/g, "_")
    .replace(/[. ]+$/, "");
  return `${/^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/i.test(stem) ? "_" : ""}${stem || "Export"}.mp4`;
}

/** New projects: 1920×1080 at 30 fps unless the UI asks otherwise (it can't yet). */
export const NEW_PROJECT = { width: 1920, height: 1080, frameRate: 30 } as const;

export interface EngineClientOptions {
  /** Milliseconds; injectable for tests. */
  now?: () => number;
  /** Unique ids for edit batch_ids. */
  newId?: () => string;
  /** Host check that a linked media file is still on disk (absolute path). Without it, media isn't checked. */
  mediaPresent?: (absolutePath: string) => Promise<boolean>;
  /** Host mapping from an absolute media path to a URL the webview can play. */
  mediaUrl?: (absolutePath: string) => string | undefined;
  timeoutMs?: number;
  /**
   * Start another engine on the same root (same binary, --no-app) for one export. The engine answers one call at a
   * time, so an export in this client's engine would hold every edit until it ends; in its own, edits go on. Its
   * close() must stop it at once (a render reads no input). Without it, exports run in this client's engine.
   */
  exportEngine?: () => Promise<LineTransport>;
  /** Delete what a stopped export engine left beside `output` (relative to the root): its .<name>.<pid>-<n>.tmp files. */
  removeExportScraps?: (output: string) => Promise<void>;
}

interface Open {
  rel: string;
  head: number;
  fps: Rational;
  seq: Sequence;
  clips: Map<string, EngineClip>;
  media: Map<string, EngineMedia>;
  storedSolo: Set<Id>;
  /** main's undo and redo state, as the engine reports it. */
  history: History;
}

type History = Pick<EditResult, "canUndo" | "canRedo" | "undoLabel">;

let counter = 0;
const defaultId = () =>
  typeof crypto !== "undefined" && "randomUUID" in crypto ? crypto.randomUUID() : `b-${Date.now().toString(36)}-${(counter++).toString(36)}`;

/**
 * TomadaClient backed by the local engine over MCP. The engine owns the
 * project, its history and every check; this client translates and never
 * edits on its own. See README.md for the mapping rules.
 */
export class EngineClient implements TomadaClient {
  readonly mode = "engine" as const;

  private readonly mcp: McpClient;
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

  constructor(
    transport: LineTransport,
    root: string,
    private readonly options: EngineClientOptions = {},
  ) {
    if (!isAbsolute(root)) throw new Error("The workspace root must be an absolute path.");
    this.root = stripVerbatim(root);
    this.mcp = new McpClient(transport, options.timeoutMs === undefined ? {} : { timeoutMs: options.timeoutMs });
    this.now = options.now ?? Date.now;
    this.newId = options.newId ?? defaultId;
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
  }

  /** The shown project's absolute path and the revision the app shows (its head as last applied). */
  protected shownProject(): { path: string; revision: number } | null {
    const p = this.shown === null ? undefined : this.open.get(this.shown);
    return p ? { path: joinRoot(this.root, p.rel), revision: p.head } : null;
  }

  /** Called when the shown project or its shown revision changes. The desktop client writes the session record. */
  protected reportShown(_shown: { path: string; revision: number } | null): void {}

  close(): void {
    this.mcp.close();
  }

  unsupported(cap: Capability): string | null {
    switch (cap) {
      case "importFiles":
      case "createFromFiles":
        return "Files dropped from the browser can't reach the engine. Choose files with the Import dialog.";
      case "export":
        return null;
      case "importPaths":
      case "redo":
        return null;
      default:
        return UNSUPPORTED_EDITS[cap] ?? null;
    }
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

  async createProject({ name, folder }: { name: string; folder: string }): Promise<Project> {
    const trimmed = name.trim();
    if (!trimmed) throw new EngineError("invalid_request", "Enter a project name.");
    if (/[\\/:*?"<>|]/.test(trimmed)) throw new EngineError("invalid_request", "Names can't contain \\ / : * ? \" < > |");
    const dir = this.folderInRoot(folder);
    const rel = dir ? `${dir}/${trimmed}.toma` : `${trimmed}.toma`;
    await this.connect();
    const status = await this.mcp.callTool<EngineStatus>("project_create", {
      project: rel,
      width: NEW_PROJECT.width,
      height: NEW_PROJECT.height,
      frame_rate: NEW_PROJECT.frameRate,
    });
    const project = await this.load(rel, status);
    this.remember(project);
    return project;
  }

  /** The id is the .toma path relative to the workspace root. */
  async openProject(id: Id): Promise<Project> {
    await this.connect();
    const status = await this.mcp.callTool<EngineStatus>("project_status", { project: id });
    const project = await this.load(id, status);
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
   * so every clip using it plays it from there. A file with other contents is refused and not linked as the asset.
   */
  async relinkMedia(projectId: Id, assetId: Id, absPath: string): Promise<MediaAsset> {
    const p = await this.require(projectId);
    const was = p.media.get(assetId);
    if (!was) throw new EngineError("not_found", "That media isn't in this project any more.");
    const rel = relativeTo(this.root, absPath);
    if (rel === null) throw EngineError.own("media", `${basename(absPath)} is outside ${this.root}. Copy it into that folder first.`);
    const m = await this.mcp.callTool<EngineMedia>("media_import", { project: p.rel, path: rel });
    if (m.hash !== assetId) {
      p.media.set(m.hash, m);
      throw EngineError.own("media", `${basename(absPath)} isn't the same file as ${was.name} (its contents differ), so ${was.name} wasn't relinked.`);
    }
    p.media.set(m.hash, m);
    return this.asset(m, p.fps);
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
        rejected.push({ name, reason: `It's outside the project workspace (${this.root}). Copy it into the workspace first.` });
        continue;
      }
      try {
        const m = await this.mcp.callTool<EngineMedia>("media_import", { project: p.rel, path: rel });
        p.media.set(m.hash, m);
        if (imported.some((a) => a.id === m.hash)) continue;
        imported.push(await this.asset(m, p.fps));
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
    const ops = toEngineOps(op, p, plan);
    if (ops.length === 0) {
      if (plan.local.size === 0) return { sequence: structuredClone(p.seq), ...p.history, changed: false };
      // Only session-held track settings changed: no engine revision, no undo step.
      this.setLocal(projectId, plan.local);
      p.seq = withLocalTracks(p.seq, this.localTracks.get(projectId), p.storedSolo);
      return { sequence: structuredClone(p.seq), ...p.history };
    }
    // Never retried here: a stale head is thrown for the UI to reload.
    await this.mcp.callTool<EngineCommit>("edit_apply", {
      project: p.rel,
      expected_revision: p.head,
      batch_id: this.newId(),
      ops,
      ...(label ? { label } : {}),
    });
    this.setLocal(projectId, plan.local);
    await this.refresh(projectId, p);
    return { sequence: structuredClone(p.seq), ...p.history };
  }

  /** Undoes the newest edit not yet undone, whoever made it, as a new revision. */
  undo(projectId: Id): Promise<EditResult | null> {
    return this.inOrder(() => this.undoNow(projectId));
  }

  private async undoNow(projectId: Id): Promise<EditResult | null> {
    const p = await this.require(projectId);
    try {
      await this.mcp.callTool<EngineUndo>("edit_undo", { project: p.rel, expected_revision: p.head });
    } catch (e) {
      if (e instanceof EngineError && e.code === "nothing_to_undo") {
        // No refresh: that would move the head past a timeline the UI hasn't shown.
        p.history = { canUndo: false, canRedo: p.history.canRedo };
        return null;
      }
      throw e;
    }
    await this.refresh(projectId, p);
    return { sequence: structuredClone(p.seq), ...p.history };
  }

  /** Makes again the edit the newest undo took back, as a new revision (contract 0.12.0). */
  redo(projectId: Id): Promise<EditResult | null> {
    return this.inOrder(() => this.redoNow(projectId));
  }

  private async redoNow(projectId: Id): Promise<EditResult | null> {
    const p = await this.require(projectId);
    try {
      await this.mcp.callTool("edit_redo", { project: p.rel, expected_revision: p.head });
    } catch (e) {
      if (e instanceof EngineError && e.code === "nothing_to_redo") {
        p.history = { ...p.history, canRedo: false };
        return null;
      }
      throw e;
    }
    await this.refresh(projectId, p);
    return { sequence: structuredClone(p.seq), ...p.history };
  }

  /**
   * Undo and redo state as of the timeline the client last handed out: taken
   * from the same project_status read, never a fresh one. A fresh read would
   * move the cached head past a sequence the UI hasn't shown, and the next
   * edit would then land on a change the user never saw without stale_revision.
   */
  async historyState(projectId: Id): Promise<History> {
    const p = await this.require(projectId);
    return { ...p.history };
  }

  /** One project_status read compared with the head last handed out; what this client holds is untouched. */
  async changedElsewhere(projectId: Id): Promise<boolean> {
    const p = this.open.get(projectId);
    if (!p) return false;
    const status = await this.mcp.callTool<EngineStatus>("project_status", { project: p.rel });
    return status.head_revision !== p.head;
  }

  /* ------------------------------------------------------------ export */

  /** Where an export of this project goes by default, relative to the workspace root. */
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
   * `signal` cancels it: that engine is stopped and its temporary files deleted. Without, it renders here, every
   * other call waits for it, and it can't be cancelled. The engine reports no progress.
   */
  async exportVideo(projectId: Id, { output = this.exportPath(projectId), signal }: { output?: string; signal?: AbortSignal } = {}): Promise<ExportResult> {
    const p = await this.require(projectId);
    if (p.seq.clips.length === 0) throw new EngineError("invalid_request", "There's nothing on the timeline to export yet.");
    const revision = p.head;
    // A missing original is named before anything starts, as Media names it.
    for (const hash of new Set(p.seq.clips.map((c) => c.assetId))) {
      const m = p.media.get(hash);
      if (!m) continue;
      // Not "missing": the engine would refuse it as not found, though it is there (it's outside this app's root).
      if (outsideWorkspace(this.root, m.path)) throw EngineError.own("media", `${m.name} can't be exported. ${outsideRoot(stripVerbatim(this.root))}`);
      if (!this.options.mediaPresent) continue;
      const abs = mediaPath(this.root, m.path);
      if (!(await this.options.mediaPresent(abs))) throw EngineError.own("media", `${m.name} is missing, so it can't be exported. Put it back at ${abs}, or import it again from its new place.`);
    }
    const seconds = sequenceDuration(p.seq) / p.seq.fps;
    const started = this.now();
    const args = { project: p.rel, output, revision, overwrite: false };
    // A render can take a while; a timeout here doesn't stop the engine, so be generous.
    const timeout = Math.min(4 * 3600_000, Math.max(10 * 60_000, seconds * 30_000));
    const r = this.options.exportEngine
      ? await this.renderApart(this.options.exportEngine, args, timeout, output, signal)
      : await this.mcp.callTool<EngineRangeRender>("render_range", args, timeout);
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
    };
  }

  /** render_range in an engine started for it, closed when it ends; `signal` stops it and deletes its scraps. */
  private async renderApart(start: () => Promise<LineTransport>, args: { project: string; output: string; revision: number; overwrite: boolean }, timeout: number, output: string, signal?: AbortSignal): Promise<EngineRangeRender> {
    const cancelled = () => new EngineError("cancelled", "Export cancelled. Nothing was saved.");
    if (signal?.aborted) throw cancelled();
    const mcp = new McpClient(await start(), { clientName: "tomada-desktop-export", ...(this.options.timeoutMs === undefined ? {} : { timeoutMs: this.options.timeoutMs }) });
    const stop = () => mcp.close();
    signal?.addEventListener("abort", stop, { once: true });
    try {
      const info = await mcp.initialize();
      if (info.contract !== ENGINE_CONTRACT) throw new EngineError("unsupported", `The export engine reports contract ${info.contract ?? "none"}, not ${ENGINE_CONTRACT}.`);
      if (signal?.aborted) throw cancelled();
      return await mcp.callTool<EngineRangeRender>("render_range", args, timeout);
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
      signal?.removeEventListener("abort", stop);
      mcp.close();
    }
  }

  /* ------------------------------------------------------------- agent */

  async agentConnection(): Promise<AgentConnection> {
    return { status: "disconnected", models: [] };
  }

  async sendAgentMessage(): Promise<AgentSendResult> {
    return {
      delivered: false,
      reason: "Not sent. The in-app agent isn't connected to the engine yet. Agents can edit this project over MCP; the app shows their changes.",
    };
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
    if (p) return p;
    await this.openProject(projectId);
    return this.open.get(projectId)!;
  }

  private async refresh(projectId: Id, p: Open) {
    const status = await this.mcp.callTool<EngineStatus>("project_status", { project: p.rel });
    this.apply(projectId, p, status);
  }

  private apply(projectId: Id, p: Open, status: EngineStatus) {
    const timeline = status.state.timeline!;
    const moved = p.head !== status.head_revision;
    p.head = status.head_revision;
    if (moved && projectId === this.shown) this.reportShown(this.shownProject());
    const main = status.branches?.find((b) => b.name === "main");
    p.history = { canUndo: main?.can_undo ?? false, canRedo: main?.can_redo ?? false, ...(main?.undo_label ? { undoLabel: main.undo_label } : {}) };
    p.clips = new Map(timeline.clips.map((c) => [c.id, c]));
    p.media = new Map(status.media.map((m) => [m.hash, m]));
    p.storedSolo = storedSolos(timeline);
    p.seq = withLocalTracks(toSequence(timeline, status.state.canvas, p.fps), this.localTracks.get(projectId), p.storedSolo);
  }

  private async load(rel: string, status: EngineStatus): Promise<Project> {
    const timeline = status.state.timeline;
    if (!timeline) {
      throw new EngineError("unsupported", "This project has no video timeline (it was made without a frame rate), so the editor can't open it.");
    }
    const fps = parseTime(timeline.frame_rate);
    const p: Open = { rel, head: status.head_revision, fps, seq: undefined as unknown as Sequence, clips: new Map(), media: new Map(), storedSolo: new Set(), history: { canUndo: false, canRedo: false } };
    this.apply(rel, p, status);
    this.open.set(rel, p);
    // A reload (an agent's edit, a stale edit) builds a new Open: the head it shows may have moved.
    if (rel === this.shown) this.reportShown(this.shownProject());
    const media = await Promise.all(status.media.map((m) => this.asset(m, fps)));
    return {
      id: rel,
      name: basename(rel).replace(/\.toma$/i, ""),
      path: joinRoot(this.root, rel),
      // The engine reports no file times; this is when the app read it.
      modifiedAt: this.now(),
      media,
      folders: [],
      sequence: structuredClone(p.seq),
    };
  }

  private async asset(m: EngineMedia, fps: Rational): Promise<MediaAsset> {
    let addedAt = this.addedAt.get(m.hash);
    if (addedAt === undefined) this.addedAt.set(m.hash, (addedAt = this.now()));
    const abs = mediaPath(this.root, m.path);
    const present = this.options.mediaPresent ? await this.options.mediaPresent(abs) : undefined;
    return toMediaAsset(m, fps, {
      root: this.root,
      addedAt,
      ...(present === undefined ? {} : { present }),
      ...(this.options.mediaUrl ? { mediaUrl: this.options.mediaUrl } : {}),
    });
  }

  private setLocal(projectId: Id, patch: Map<Id, LocalTrack>) {
    if (patch.size === 0) return;
    let local = this.localTracks.get(projectId);
    if (!local) this.localTracks.set(projectId, (local = new Map()));
    mergeLocal(local, patch);
  }

  private remember(project: Project) {
    const now = this.now();
    const rel = project.id;
    const existing = this.recents.find((r) => r.id === rel);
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
