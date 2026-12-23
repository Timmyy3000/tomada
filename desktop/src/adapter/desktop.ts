import type { AgentConnection, AgentModel, ChatMessage, MediaAsset, RecentProject } from "../domain/types";
import { AgentLink, type ProviderEvent } from "./agent";
import type { AgentSendResult, ExportProgress, ExportResult, ImportResult, ProjectCopyResult } from "./client";
import { EngineClient, EXPORTS_DIR, exportFileNameFor } from "./engine/engineClient";
import { EngineError } from "./engine/mcp";
import { devApp } from "../devApp";
import { ENGINE_BUILD } from "./host/engineVersion";
import { host, MEDIA_EXTENSIONS, type Host } from "./host/host";
import { relativeToRoot, toEngineRelative } from "./host/paths";
import { spawnAgentHost, spawnEngine, spawnLiveEngine } from "./host/tauriTransport";
import type { LineTransport } from "./engine/transport";
import type { LiveTransport } from "../live/engine";
import type { TomadaClient } from "./client";
import { withProjectsAnywhere } from "./projects";

const launchWorkspace = (): string | null => (import.meta.env as Record<string, string | undefined>).VITE_TOMADA_WORKSPACE?.trim() || null;

const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;
/** The same folder whatever the separators, a trailing one or, for a Windows drive path, the letter case. */
const sameFolder = (a: string, b: string) => {
  const norm = (p: string) => {
    const s = p.replace(/\\/g, "/").replace(/\/+$/, "");
    return /^[A-Za-z]:/.test(s) ? s.toLowerCase() : s;
  };
  return norm(a) === norm(b);
};
const isMediaPath = (p: string) => (MEDIA_EXTENSIONS as readonly string[]).includes(/\.([^.\\/]+)$/.exec(p)?.[1]?.toLowerCase() ?? "");
const messageOf = (e: unknown) => (e instanceof Error ? e.message : String(e));

/**
 * The engine client as the desktop app runs it: media plays through the asset
 * protocol, and Import goes through the native file dialog, copying files from
 * outside the workspace into its media folder first.
 */
export class DesktopEngineClient extends EngineClient {
  /** Projects removed from Home this session; the workspace scan must not bring them back. */
  private readonly removed = new Set<string>();

  constructor(
    transport: LineTransport,
    private readonly workspace: string,
    private readonly os: Pick<Host, "pickMedia" | "pickProject" | "showWorkspace" | "revealPath" | "playVideo" | "ensureInWorkspace" | "prepareExport" | "resolveInWorkspace" | "fileUrl" | "listProjects" | "reportProjects" | "removeExportScraps" | "fileOnDisk" | "outsideMedia" | "answerOutsideMedia"> & Partial<Pick<Host, "previewFolder">> = host,
    /** Starts another engine on this workspace for an export, so edits go on while it renders. */
    exportEngine?: () => Promise<LineTransport>,
    /** Starts the agent host for a project file, on the first agent request. */
    agentHost: (project: string) => Promise<LineTransport> = spawnAgentHost,
    /** Starts the engine that draws the live preview. */
    liveEngine?: () => Promise<LiveTransport>,
  ) {
    super(transport, workspace, {
      mediaUrl: (abs) => os.fileUrl(abs),
      // A moved or deleted original shows missing in Media, and Export names it before starting anything.
      mediaPresent: (abs) => os.fileOnDisk(abs),
      // Outside the workspace: preview gets the files the user allowed (export still can't read them, and says so).
      outsideMedia: (project, paths) => os.outsideMedia(project, paths),
      answerOutsideMedia: (project, paths, allow) => os.answerOutsideMedia(project, paths, allow),
      ...(os.previewFolder ? { previewFolder: () => os.previewFolder!(workspace, ENGINE_BUILD) } : {}),
      ...(exportEngine ? { exportEngine, removeExportScraps: (output: string) => os.removeExportScraps(workspace, output) } : {}),
    });
    this.backgroundExport = !!exportEngine;
    this.live = liveEngine && new AheadOfTime(liveEngine);
    this.liveEngine = this.live && (() => this.live!.take());
    this.agent = new AgentLink(agentHost, (method, params, signal) => this.agentTools(method, params, signal));
  }

  readonly liveEngine: ((projectId: string) => Promise<LiveTransport>) | undefined;
  private readonly live: AheadOfTime | undefined;
  private readonly agent: AgentLink;

  /** Not before a project is open: the agent works in the open project's folder, one host per folder. */
  override agentConnection(projectId?: string): Promise<AgentConnection> {
    return projectId ? this.agent.connection(this.projectFile(projectId)) : Promise.resolve({ status: "disconnected", models: [] });
  }

  agentModels(projectId: string, provider: "claude" | "codex"): Promise<AgentModel[] | null> {
    return this.agent.models(this.projectFile(projectId), provider);
  }

  /** The project's file: the native side starts the agent host in its folder. */
  private projectFile(projectId: string): string {
    return this.os.resolveInWorkspace(this.workspace, projectId);
  }

  override sendAgentMessage(projectId: string, chatId: string, message: ChatMessage, model: { id: string; effort?: string }, onEvent: (e: ProviderEvent) => void): Promise<AgentSendResult> {
    return this.agent.send(chatId, this.projectFile(projectId), projectId, message, model, onEvent);
  }

  approveAgent(chatId: string, approvalId: string, allow: boolean): void {
    this.agent.approve(chatId, approvalId, allow);
  }

  stopAgent(chatId: string): void {
    this.agent.interrupt(chatId);
  }

  /** The live preview's engine starts once this one is there, so that the first picture of a project doesn't wait for it. */
  override async connect(): ReturnType<EngineClient["connect"]> {
    const info = await super.connect();
    this.live?.ready();
    return info;
  }

  override close(): void {
    this.live?.close();
    this.agent.close();
    super.close();
  }

  readonly backgroundExport: boolean;

  /** The session record lists the project shown (none on Home), on the main branch, the only one the app shows. */
  protected override reportShown(shown: { path: string; revision: number } | null): void {
    void this.os.reportProjects(shown ? [{ path: shown.path, branch: "main", revision: shown.revision }] : []);
  }

  /**
   * The engine keeps no list of projects, so recents last one session. Add the
   * workspace's .toma files after them, so saved projects can be reopened after
   * a restart. Their length and frame rate are known once opened.
   */
  override async listRecents(): Promise<RecentProject[]> {
    const recents = await super.listRecents();
    let files: string[] = [];
    try {
      files = await this.os.listProjects(this.workspace);
    } catch {
      return recents;
    }
    const known = new Set(recents.map((r) => r.id));
    const saved = files
      .filter((rel) => !known.has(rel) && !this.removed.has(rel))
      .map(
        (rel): RecentProject => ({
          id: rel,
          name: baseName(rel).replace(/\.toma$/i, ""),
          folder: this.os.resolveInWorkspace(this.workspace, rel).replace(/[\\/][^\\/]+$/, ""),
          path: this.os.resolveInWorkspace(this.workspace, rel),
          modifiedAt: 0,
          openedAt: 0,
          duration: 0,
          fps: 0,
          missing: false,
        }),
      );
    return [...recents, ...saved];
  }

  /** Hides the card for this session; the project file stays in the workspace. */
  override async removeRecent(id: string): Promise<void> {
    this.removed.add(id);
    await super.removeRecent(id);
  }

  /** Undo of a removal. A project the workspace scan lists anyway is not added a second time. */
  override async restoreRecent(recent: RecentProject): Promise<void> {
    this.removed.delete(recent.id);
    // A card that came from the workspace scan (never opened this session) comes back from the scan.
    if (recent.openedAt !== 0) await super.restoreRecent(recent);
  }

  /**
   * Export to the workspace's exports folder, made if needed, under a name no
   * other file has: an earlier export is never replaced.
   */
  override async exportVideo(projectId: string, options: { name?: string; output?: string; signal?: AbortSignal; onProgress?: (p: ExportProgress) => void } = {}): Promise<ExportResult> {
    const { name, ...rest } = options;
    return super.exportVideo(projectId, { ...rest, output: options.output ?? (await this.os.prepareExport(this.workspace, EXPORTS_DIR, exportFileNameFor(projectId, name))) });
  }

  pickMediaPaths(): Promise<string[]> {
    return this.os.pickMedia();
  }

  pickProjectPath(): Promise<string | null> {
    return this.os.pickProject();
  }

  showWorkspace(): Promise<void> {
    return this.os.showWorkspace();
  }

  /** An exported video in the default player: the only files this app opens are its MP4s. */
  openPath(path: string): Promise<void> {
    return this.os.playVideo(path);
  }

  revealPath(path: string): Promise<void> {
    return this.os.revealPath(path);
  }

  /** Its path from the workspace, at any depth: an Editable project copy is in exports/<name>/. */
  projectAt(path: string): string | null {
    const rel = relativeToRoot(this.workspace, path);
    return rel === null ? null : toEngineRelative(rel);
  }

  /** The same exports folder, made if needed. The name stays as typed: a folder already there is the engine's to refuse. */
  override async exportProject(projectId: string, folderName: string, options: { signal?: AbortSignal; onProgress?: (p: ExportProgress) => void } = {}): Promise<ProjectCopyResult> {
    await this.os.prepareExport(this.workspace, EXPORTS_DIR, folderName);
    return super.exportProject(projectId, folderName, options);
  }

  /** Native Import: null when the dialog was cancelled. */
  async pickAndImport(projectId: string): Promise<ImportResult | null> {
    const picked = await this.os.pickMedia();
    if (picked.length === 0) return null;
    return this.importNative(projectId, picked);
  }

  /**
   * Files dropped from the OS: the same steps as Import, after refusing what
   * the dialog would not have offered (folders, other file types). This is the
   * single entry point for dropped files; a faster import pipeline replaces
   * its body.
   */
  async importDroppedPaths(projectId: string, dropped: string[]): Promise<ImportResult> {
    const rejected: ImportResult["rejected"] = [];
    const media = dropped.filter((p) => {
      if (isMediaPath(p)) return true;
      rejected.push({ name: baseName(p), reason: `Only media files can be imported (${MEDIA_EXTENSIONS.join(", ")}). For a folder, drop the files inside it.` });
      return false;
    });
    const result = media.length ? await this.importNative(projectId, media) : { imported: [], rejected: [] };
    return { imported: result.imported, rejected: [...rejected, ...result.rejected] };
  }

  /** Copy the file of media this app can't read (outside the workspace) into its media folder and relink it there. */
  async copyMediaIn(projectId: string, assetId: string): Promise<MediaAsset> {
    const from = await this.mediaFile(projectId, assetId);
    if (!from) throw new EngineError("not_found", "That media isn’t in this project any more.");
    const rel = await this.os.ensureInWorkspace(this.workspace, from);
    return this.relinkMedia(projectId, assetId, this.os.resolveInWorkspace(this.workspace, rel));
  }

  /** Choose where a missing file is now (copied in when it's outside the workspace) and relink the media to it. */
  async locateMedia(projectId: string, assetId: string): Promise<MediaAsset | null> {
    const picked = (await this.os.pickMedia())[0];
    if (!picked) return null;
    const rel = await this.os.ensureInWorkspace(this.workspace, picked);
    return this.relinkMedia(projectId, assetId, this.os.resolveInWorkspace(this.workspace, rel));
  }

  /** Copy files from outside the workspace into its media folder, then link them in the project. */
  private async importNative(projectId: string, picked: string[]): Promise<ImportResult> {
    const paths: string[] = [];
    const rejected: ImportResult["rejected"] = [];
    for (const p of picked) {
      try {
        paths.push(this.os.resolveInWorkspace(this.workspace, await this.os.ensureInWorkspace(this.workspace, p)));
      } catch (e) {
        rejected.push({ name: baseName(p), reason: `Couldn’t copy it into the workspace: ${messageOf(e)}` });
      }
    }
    const result = paths.length ? await this.importPaths(projectId, paths) : { imported: [], rejected: [] };
    return { imported: result.imported, rejected: [...rejected, ...result.rejected] };
  }
}

/** One live engine, started before it is asked for: the graphics card takes most of a second to start. */
class AheadOfTime {
  private waiting: Promise<LiveTransport> | null = null;
  private taken = false;
  private closed = false;

  constructor(private readonly start: () => Promise<LiveTransport>) {}

  ready() {
    if (this.closed || this.waiting || this.taken) return;
    this.waiting = this.start();
    // Whoever takes it hears that it couldn't start.
    this.waiting.catch(() => {});
  }

  /** The one waiting, or a new one. When it is closed, the next project's gets ready. */
  async take(): Promise<LiveTransport> {
    const mine = this.waiting ?? this.start();
    this.waiting = null;
    this.taken = true;
    const engine = await mine;
    return {
      ...engine,
      close: async () => {
        await engine.close();
        this.taken = false;
        this.ready();
      },
    };
  }

  close() {
    this.closed = true;
    void this.waiting?.then((engine) => engine.close()).catch(() => {});
    this.waiting = null;
  }
}

/** The live preview's engine for a folder. ponytail: on in Tomada Dev only, until it has proven itself there. */
const live = (folder: string) => (devApp ? () => spawnLiveEngine(folder) : undefined);

/**
 * Start the engine for the default workspace, check its contract, and return
 * the connected client. Throws with a readable message when the engine can't
 * start or doesn't match the pin.
 *
 * Only the default workspace can be opened for now: the host grants file and
 * media access to that folder alone, so any other one would fail at start. A
 * different launch or remembered workspace is ignored with a console warning.
 */
export async function startDesktopEngine(
  os: Host = host,
  spawn: (root: string) => Promise<LineTransport> = spawnEngine,
  /** A workspace given at launch (VITE_TOMADA_WORKSPACE); wins over the remembered one. Null means none (undefined would fall back to the env). */
  given: string | null = launchWorkspace(),
): Promise<DesktopEngineClient> {
  const root = await os.defaultWorkspace();
  const wanted = given || os.lastWorkspace();
  if (wanted && !sameFolder(wanted, root)) {
    console.warn(`Tomada: the workspace "${wanted}" can't be opened yet. Only the default workspace is supported for now; using "${root}".`);
  }
  await os.ensureWorkspace(root);
  os.rememberWorkspace(root);
  void os.reportRoots([root]);
  const client = new DesktopEngineClient(await spawn(root), root, os, () => spawn(root), undefined, live(root));
  try {
    await client.connect();
  } catch (e) {
    client.close();
    throw e;
  }
  return client;
}

/** The app's client: the workspace, and projects the user chose anywhere else (projects.ts). */
export async function startDesktop(os: Host = host, spawn: (root: string) => Promise<LineTransport> = spawnEngine): Promise<TomadaClient> {
  const base = await startDesktopEngine(os, spawn);
  const elsewhere = async (folder: string) => {
    const client = new DesktopEngineClient(await spawn(folder), folder, os, () => spawn(folder), undefined, live(folder));
    try {
      await client.connect();
    } catch (e) {
      client.close();
      throw e;
    }
    return client;
  };
  return withProjectsAnywhere(base, base.defaultFolder, elsewhere, os, await os.newProjectsFolder());
}
