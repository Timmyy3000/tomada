import { DEFAULT_FRAME } from "../domain/properties";
import { applyEdit } from "../domain/edits";
import type { Id, MediaAsset, Project, RecentProject } from "../domain/types";
import type { AgentSendResult, Capability, EditResult, ImportResult, TomadaClient } from "./client";
import { demoAgent, demoProject, demoRecents, FPS } from "./fixtures";
import { kindOf, probeFile, rejectReason } from "./probe";
import { ImportRefused, LIMITS, Limiter, type ImportOne } from "./importQueue";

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
    if (cap === "importPaths") return "Demo mode imports files chosen in the browser.";
    if (cap === "export") return "Export needs the engine. Demo mode doesn't export.";
    return null;
  }
  private recents: RecentProject[];
  private projects = new Map<Id, Project>();
  private history = new Map<Id, { past: Project["sequence"][]; future: Project["sequence"][] }>();

  constructor(options: { empty?: boolean } = {}) {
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

  async createProject({ name, folder }: { name: string; folder: string }) {
    const trimmed = name.trim();
    if (!trimmed) throw new Error("Enter a project name.");
    if (/[\\/:*?"<>|]/.test(trimmed)) throw new Error("Names can't contain \\ / : * ? \" < > |");
    if (this.recents.some((r) => r.folder === folder && r.name.toLowerCase() === trimmed.toLowerCase())) {
      throw new Error("A project with this name is already in this folder.");
    }
    const project = this.blank(trimmed, folder);
    this.track(project, folder);
    // Never hand out the adapter's own object: later imports mutate it.
    return structuredClone(project);
  }

  async openProject(id: Id) {
    const recent = this.recents.find((r) => r.id === id);
    if (recent?.missing) throw new Error(`${recent.name}.toma isn't at ${recent.folder} any more.`);
    const project = this.projects.get(id);
    if (!project) throw new Error("This project couldn't be found.");
    if (recent) recent.openedAt = Date.now();
    return structuredClone(project);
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
    // One video opens with a linked clip; several stay in the bin (timeline empty).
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

  /** Probes run in parallel (light browser work); results keep the order given. */
  async importFiles(projectId: Id, files: File[]): Promise<ImportResult> {
    const project = this.require(projectId);
    const limit = new Limiter(LIMITS.demo.reading);
    const settled = await Promise.all(
      files.map(async (file): Promise<MediaAsset | { name: string; reason: string }> => {
        const reason = rejectReason(file);
        if (reason) return { name: file.name, reason };
        try {
          return await limit.run(() => probeFile(file, project.sequence.fps, nextId("m")));
        } catch (e) {
          return { name: file.name, reason: (e as Error).message };
        }
      }),
    );
    const imported = settled.filter((r): r is MediaAsset => "id" in r);
    const rejected = settled.filter((r): r is { name: string; reason: string } => !("id" in r));
    project.media.push(...imported);
    return structuredClone({ imported, rejected });
  }

  /** One file for the background queue: a browser probe, nothing copied. */
  readonly importOne: ImportOne = async (projectId, source, step) => {
    const project = this.require(projectId);
    const file = source.file;
    if (!file) throw new ImportRefused("Demo mode imports files chosen in the browser.");
    const reason = rejectReason(file);
    if (reason) throw new ImportRefused(reason);
    const asset = await step("reading", () => probeFile(file, project.sequence.fps, nextId("m")));
    // The project may have been left and reopened meanwhile; it is the same object here.
    project.media.push(asset);
    return structuredClone(asset);
  };

  async applyEdit(projectId: Id, op: Parameters<TomadaClient["applyEdit"]>[1]) {
    const project = this.require(projectId);
    const durations = new Map(project.media.map((m) => [m.id, m.duration]));
    const next = applyEdit(project.sequence, op, (id) => durations.get(id) ?? Number.MAX_SAFE_INTEGER);
    // An edit that changes nothing (a trim clamped to zero) is not a step to undo.
    if (JSON.stringify(next) === JSON.stringify(project.sequence)) return { ...this.result(projectId, project.sequence), changed: false };
    const h = this.historyOf(projectId);
    h.past.push(project.sequence);
    h.future = [];
    project.sequence = next;
    return this.result(projectId, project.sequence);
  }

  async historyState(projectId: Id) {
    const h = this.historyOf(projectId);
    return { canUndo: h.past.length > 0, canRedo: h.future.length > 0 };
  }

  private result(projectId: Id, sequence: Project["sequence"]): EditResult {
    const h = this.historyOf(projectId);
    return { sequence: structuredClone(sequence), canUndo: h.past.length > 0, canRedo: h.future.length > 0 };
  }

  async undo(projectId: Id) {
    const project = this.require(projectId);
    const h = this.historyOf(projectId);
    const prev = h.past.pop();
    if (!prev) return null;
    h.future.push(project.sequence);
    project.sequence = prev;
    return this.result(projectId, prev);
  }

  async redo(projectId: Id) {
    const project = this.require(projectId);
    const h = this.historyOf(projectId);
    const next = h.future.pop();
    if (!next) return null;
    h.past.push(project.sequence);
    project.sequence = next;
    return this.result(projectId, next);
  }

  private historyOf(id: Id) {
    let h = this.history.get(id);
    if (!h) this.history.set(id, (h = { past: [], future: [] }));
    return h;
  }

  async agentConnection() {
    return demoAgent();
  }

  async sendAgentMessage(): Promise<AgentSendResult> {
    return {
      delivered: false,
      reason: "Not sent. Demo mode has no agent connected. Connect Claude Code or Codex in Settings to send requests.",
    };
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
