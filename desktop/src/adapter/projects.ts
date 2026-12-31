import type { Answers, ProviderEvent, Reply } from "../../agent-host/events";
import type { Frames, Id, Project, RecentProject } from "../domain/types";
import { fileOf, MAIN, versionId, versionOf } from "../domain/versions";
import type { FolderProblem, NewProject, TomadaClient } from "./client";
import type { DesktopEngineClient } from "./desktop";
import type { Host } from "./host/host";
import { joinNative } from "./host/paths";
import type { HomeLooks } from "./homeLooks";
import { KeptPictures, laterFrame } from "./keptPictures";

/*
 * Projects in any folder. The workspace has the client it always had, and its projects keep their ids (paths from the
 * workspace). A project anywhere else goes by its full path, and is opened by a client of its own, whose engine can
 * reach that project's folder and nothing else. One in a folder inside the workspace can be either: its media is found
 * from the folder its engine was started in, so it always gets the kind it was made with (`rooted`). Which files the app may open is the native side's to say
 * (src-tauri/src/projects.rs): here is only the routing.
 */

export type ProjectsHost = Pick<Host, "openChosenProject" | "lookAtChosenProject" | "projectFiles" | "recentProjects" | "forgetProject" | "restoreProject" | "projectRooted" | "rootProject" | "newProjectsFolder" | "pickNewProjectsFolder" | "resetNewProjectsFolder" | "pickProjectFolder" | "useForNewProjects" | "folderProblem">;

/** Folder clients kept once nothing shows them, for their chats, unfinished work and a quick way back. */
const KEPT = 3;

interface Folder {
  client: DesktopEngineClient;
  /** Calls not answered yet: an export or an agent's turn goes on after its project is left. */
  busy: number;
  used: number;
}

/** A project outside the workspace: the full path of a .toma file, in any of its versions. */
export const isElsewhere = (id: unknown): id is Id => typeof id === "string" && /\.toma$/i.test(fileOf(id)) && /^(?:[A-Za-z]:[\\/]|[\\/])/.test(id);
const split = (path: string): [folder: string, name: string] => {
  const at = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return [path.slice(0, at), path.slice(at + 1)];
};
const fileName = (path: string) => path.replace(/^.*[\\/]/, "").replace(/\.toma$/i, "");
type File = Awaited<ReturnType<Host["projectFiles"]>>[number];
/** One key for a path however it is written; Windows ignores case, and only its paths start with a drive or \\. */
const keyOf = (path: string) => {
  const p = path.replace(/\\/g, "/").replace(/\/+$/, "");
  return /^(?:[A-Za-z]:|\/\/)/.test(p) ? p.toLowerCase() : p;
};

class Projects {
  private readonly folders = new Map<string, Promise<Folder>>();
  private readonly live = new Map<string, Folder>();
  private readonly exits = new Set<() => void>();
  /** Length and rate of projects opened in this run, for their cards. */
  private readonly seen = new Map<string, Pick<RecentProject, "duration" | "fps">>();
  /** Engines that stopped by themselves and are not started again yet. */
  private readonly dead = new Set<DesktopEngineClient>();
  private readonly pictures = new KeptPictures();
  /** Looks that found nothing to show, in this run: not made again while the file is as it was then. */
  private readonly fruitless = new Map<string, { modified: number; card: "unreadable" | "newer" | "none" }>();
  /** Puts back the pictures of projects removed from Recent in this run. */
  private readonly takenOff = new Map<string, () => Promise<void>>();
  private shown: Id | null = null;
  private uses = 0;

  constructor(
    readonly base: DesktopEngineClient,
    private readonly workspace: string,
    private readonly open: (folder: string) => Promise<DesktopEngineClient>,
    private readonly host: ProjectsHost,
    /** Where new projects go; null is the workspace. */
    private newFolder: string | null,
    /** Without it no picture is made of a project that wasn't opened. */
    private readonly looks?: HomeLooks,
  ) {
    base.onEngineExit(() => void this.dead.add(base));
  }

  get defaultFolder(): string {
    return this.newFolder ?? this.workspace;
  }

  /** The client that has `id`, and what it calls it. */
  at(id: Id): { folder: Folder; id: Id } | null {
    const [folder, name] = split(id);
    const f = this.live.get(keyOf(folder));
    return f ? { folder: f, id: name } : null;
  }

  private folder(path: string): Promise<Folder> {
    const key = keyOf(path);
    const known = this.folders.get(key);
    if (known) return known;
    const started = this.open(path).then((client) => {
      const f: Folder = { client, busy: 0, used: ++this.uses };
      this.live.set(key, f);
      if (this.heard) client.hearAgent(this.heard);
      client.onEngineExit(() => {
        // Only the project on screen has something to say; any other starts again when it is next opened.
        if (this.shown && isElsewhere(this.shown) && this.at(this.shown)?.folder === f) {
          this.dead.add(client);
          for (const cb of this.exits) cb();
        } else this.drop(key);
      });
      return f;
    });
    this.folders.set(key, started);
    started.catch(() => this.folders.delete(key));
    return started;
  }

  private drop(key: string): void {
    const f = this.live.get(key);
    this.live.delete(key);
    this.folders.delete(key);
    if (f) this.dead.delete(f.client);
    f?.client.close();
  }

  private tidy(): void {
    const shown = this.shown && isElsewhere(this.shown) ? this.at(this.shown)?.folder : undefined;
    const idle = [...this.live].filter(([, f]) => !f.busy && f !== shown).sort(([, a], [, b]) => b.used - a.used);
    for (const [key] of idle.slice(KEPT)) this.drop(key);
  }

  projectAt(path: string): Id | null {
    return this.base.projectAt(path) ?? (isElsewhere(path) ? path : null);
  }

  /** Whether the project at `path` is opened by an engine of its own folder. */
  private async rooted(path: string): Promise<boolean> {
    const rel = this.base.projectAt(path);
    if (rel === null) return true;
    if (!/[\\/]/.test(rel)) return false;
    const noted = await this.host.projectRooted(path).catch(() => null);
    if (noted !== null) return noted;
    // From before that was noted, or brought here: the workspace's engine opens it, as it always did, unless its own
    // folder's really finds all that one does and more. Each is asked, as only it knows what it makes of a path.
    const here = await this.base.mediaFound(rel).catch(() => null);
    if (!here || here.all) return false;
    const [folder, name] = split(path);
    const running = this.folders.has(keyOf(folder));
    const beside = await this.folder(folder)
      .then((f) => f.client.mediaFound(name))
      .catch(() => null);
    // What one side is sure of against all the other may have: a file that couldn't be looked at decides nothing.
    type Finds = { found: Set<string>; maybe: Set<string> };
    const more = (a: Finds, b: Finds) => a.found.size > b.found.size + b.maybe.size && [...b.found, ...b.maybe].every((h) => a.found.has(h));
    const own = !!beside && more(beside, here);
    // A guess would stay for good: noted only when it is none.
    if (own || (beside && more(here, beside))) await this.host.rootProject(path, own).catch(() => {});
    if (!own && !running) this.drop(keyOf(folder));
    return own;
  }

  async openProject(id: Id, options?: { quick?: boolean }): Promise<Project> {
    this.looks?.stop();
    // Shown already: a refresh after an edit, not the user choosing it again.
    // Another version of it is in the same file, with the same engine.
    const same = this.shown !== null && fileOf(id) === fileOf(this.shown);
    const open = same && isElsewhere(id) ? this.at(id) : null;
    if (open) return this.openIn(open.folder, id, options);
    if (same) return this.base.openProject(id, options);
    if (versionOf(id) !== MAIN) {
      // The file first: that says where it is, and which engine has it.
      const to = versionId((await this.openProject(fileOf(id), { quick: true })).id, versionOf(id));
      const at = isElsewhere(to) ? this.at(to) : null;
      return at ? this.openIn(at.folder, to, options) : this.base.openProject(to, options);
    }
    const path = isElsewhere(id) ? id : joinNative(this.workspace, id);
    const inside = this.base.projectAt(path);
    if (!(await this.rooted(path))) return this.base.openProject(inside ?? id, options);
    // Inside the workspace the app has access already, whoever chose it; choosing puts it in Recent.
    const chosen = this.host.openChosenProject(path);
    const real = inside === null ? await chosen : await chosen.catch(() => path);
    return this.openIn(await this.folder(split(real)[0]), real, options);
  }

  private async openIn(f: Folder, path: string, options?: { quick?: boolean }): Promise<Project> {
    f.used = ++this.uses;
    return this.named(await f.client.openProject(split(path)[1], options), path);
  }

  async createProject(input: NewProject): Promise<Project> {
    this.looks?.stop();
    if (keyOf(input.folder) === keyOf(this.workspace)) return this.base.createProject(input);
    // Its drive can have been plugged in since the app started: that opens it again.
    await this.host.newProjectsFolder();
    const f = await this.folder(input.folder);
    f.used = ++this.uses;
    const project = await f.client.createProject({ ...input, folder: "" });
    const path = await this.host.openChosenProject(joinNative(input.folder, project.id));
    // Its media will be found from here, wherever new projects go later.
    if (this.base.projectAt(path) !== null) await this.host.rootProject(path, true, true);
    return this.named(project, path);
  }

  /** Its client knows the file by its name alone. */
  async createVersion(id: Id, title: string): Promise<Id> {
    const at = isElsewhere(id) ? this.at(id) : null;
    return versionId(id, versionOf(await (at?.folder.client ?? this.base).createVersion(at?.id ?? id, title)));
  }

  private named(project: Project, path: string): Project {
    if (versionOf(path) === MAIN) this.seen.set(keyOf(path), { duration: project.sequence.clips.reduce((n, c) => Math.max(n, c.start + c.duration), project.sequence.graphicsEnd ?? 0), fps: project.sequence.fps });
    return { ...project, id: path };
  }

  async listRecents(): Promise<RecentProject[]> {
    const [here, chosen] = await Promise.all([this.base.listRecents(), this.host.recentProjects().catch(() => [])]);
    // The workspace's own list has what is at its top, and what this run opened. A project further down that it lacks was
    // chosen, or made in the folder for new ones.
    const listed = new Set(here.map((r) => keyOf(r.path)));
    const elsewhere = chosen
      .filter((c) => {
        const id = this.base.projectAt(c.path);
        return id === null || (/[\\/]/.test(id) && !listed.has(keyOf(c.path)));
      })
      .map((c): RecentProject => {
        const [folder, name] = split(c.path);
        return { id: c.path, name: fileName(name), folder, path: c.path, modifiedAt: c.opened, openedAt: c.opened, duration: 0, fps: 0, ...this.seen.get(keyOf(c.path)), missing: !c.present };
      });
    const all = [...here, ...elsewhere].sort((a, b) => b.openedAt - a.openedAt);
    const files = await this.host.projectFiles(all.map((r) => r.path)).catch(() => []);
    return Promise.all(all.map((r, i) => this.dressed(r, files[i] ?? null)));
  }

  /** `r` with its picture and what is known of the film, as `file` is now. */
  private async dressed(r: RecentProject, file: File): Promise<RecentProject> {
    const key = this.pictureKey(r.id);
    const [thumbnailUrl, about] = await Promise.all([this.pictures.url(key).catch(() => undefined), this.pictures.about(key).catch(() => undefined)]);
    const fresh = !!about && !!file && (thumbnailUrl || about.empty) && (about.modified === undefined ? file.modified <= about.at : file.modified === about.modified);
    // Kept while the project was open, when nobody asked for the file's time.
    if (fresh && about.modified === undefined) void this.pictures.note(key, { ...about, modified: file.modified }).catch(() => {});
    const failed = this.fruitless.get(key);
    const known = failed && failed.modified === file?.modified ? failed.card : undefined;
    const card = r.missing || !file ? undefined : fresh ? (about.empty ? "empty" : undefined) : (known ?? (!this.looks ? undefined : file.settled ? "wanted" : "none"));
    // What this run opened it knows better than what was kept, unless the file is still the one that was looked at.
    const film = about && (fresh || !r.fps) ? { name: about.name ?? fileName(r.path), duration: about.duration, fps: about.fps } : {};
    const { thumbnailUrl: _, card: __, ...bare } = r;
    return { ...bare, ...film, ...(file ? { modifiedAt: file.modified } : {}), ...(thumbnailUrl ? { thumbnailUrl } : {}), ...(card ? { card } : {}) };
  }

  async lookAtRecent(recent: RecentProject, signal: AbortSignal): Promise<RecentProject | null> {
    const file = (await this.host.projectFiles([recent.path]))[0];
    if (!this.looks || !file?.settled || signal.aborted) return null;
    const key = this.pictureKey(recent.id);
    const { root, project } = await this.placeOf(recent.path);
    const at = Date.now();
    const about = await this.pictures.about(key).catch(() => undefined);
    // An engine that stopped at it, or was at it too long, wouldn't do better at the next try.
    const found = await this.looks.look(root, project, about?.frame, signal).catch(() => "none" as const);
    if (found === null) return null;
    if (typeof found === "string") this.fruitless.set(key, { modified: file.modified, card: found });
    else {
      const { picture, empty, ...film } = found;
      if (!picture && !empty) this.fruitless.set(key, { modified: file.modified, card: "none" });
      // One that can't be kept (a full disk) is said once, and not looked for again.
      await this.pictures.put(key, picture, { ...film, at, modified: file.modified, ...(empty ? { empty: true as const } : {}) }).catch(() => this.fruitless.set(key, { modified: file.modified, card: "none" }));
    }
    return this.dressed(recent, file);
  }

  /** The folder a look's engine starts in, and the project from there: the one opening it would take, as far as that was ever settled. */
  private async placeOf(path: string): Promise<{ root: string; project: string }> {
    const rel = this.base.projectAt(path);
    const own = rel === null || (/[\\/]/.test(rel) && (await this.host.projectRooted(path).catch(() => null)) === true);
    if (!own) return { root: this.workspace, project: rel };
    const [root, project] = split(rel === null ? await this.host.lookAtChosenProject(path) : path);
    return { root, project };
  }

  private pictureKey(id: Id): string {
    return keyOf(isElsewhere(id) ? fileOf(id) : joinNative(this.workspace, fileOf(id)));
  }

  /** Home's picture of a project: `url` is the engine's picture of `frame`, where the playhead stands. */
  async keepPicture(id: Id, url: string, frame: Frames, signal: AbortSignal): Promise<void> {
    // Home shows the film as its main version is.
    if (versionOf(id) !== MAIN) return;
    const at = isElsewhere(id) ? this.at(id) : { folder: { client: this.base }, id };
    const project = at?.folder.client.enginePicture(at.id);
    if (!at || !project) return;
    const { fps, total, name } = at.folder.client.lengthOf(at.id) ?? { fps: 30, total: 0 };
    const later = async (seconds: number) => {
      const next = laterFrame(frame, seconds, fps, total);
      return next === null ? null : `${await project.frame(next, "home-picture", signal)}?${id}-${next}`;
    };
    await this.pictures.keep(this.pictureKey(id), url, later, signal, { frame, duration: total, fps, ...(name ? { name } : {}) });
  }
  // One in a folder inside the workspace can be in both lists.
  async removeRecent(id: Id): Promise<void> {
    const key = this.pictureKey(id);
    const back = await this.pictures.remove(key).catch(() => null);
    if (back) this.takenOff.set(key, back);
    if (!isElsewhere(id)) await this.base.removeRecent(id);
    if (isElsewhere(id) || /[\\/]/.test(id)) await this.host.forgetProject(isElsewhere(id) ? id : joinNative(this.workspace, id));
  }
  async restoreRecent(recent: RecentProject): Promise<void> {
    await this.takenOff.get(this.pictureKey(recent.id))?.().catch(() => {});
    if (!isElsewhere(recent.id)) await this.base.restoreRecent(recent);
    if (isElsewhere(recent.id) || /[\\/]/.test(recent.id)) await this.host.restoreProject(isElsewhere(recent.id) ? recent.id : joinNative(this.workspace, recent.id));
  }

  /** Each folder's client reports what it shows: the one that shows something last, so that is what stands. */
  showing(id: Id | null): void {
    this.shown = id;
    const at = id !== null && isElsewhere(id) ? this.at(id) : null;
    for (const f of this.live.values()) if (f !== at?.folder) f.client.showing(null);
    if (at) {
      this.base.showing(null);
      at.folder.client.showing(at.id);
    } else this.base.showing(id);
    // One whose engine stopped while it was shown starts afresh when it is next opened.
    for (const [key, f] of [...this.live]) if (f !== at?.folder && this.dead.has(f.client)) this.drop(key);
    this.tidy();
  }

  /** By path, not by project: it needs no engine. */
  revealPath(path: string): Promise<void> {
    return this.base.revealPath(path);
  }

  // A chat's id names no project: its own client knows it, and the others do nothing with it.
  approveAgent(chatId: Id, approvalId: string, reply: Reply): void {
    for (const c of this.all()) c.approveAgent(chatId, approvalId, reply);
  }
  answerAgent(chatId: Id, approvalId: string, answers: Answers): void {
    for (const c of this.all()) c.answerAgent(chatId, approvalId, answers);
  }
  endForAgent(chatId: Id, taskId: string): void {
    for (const c of this.all()) c.endForAgent(chatId, taskId);
  }
  private heard: ((chatId: Id, e: ProviderEvent) => void) | null = null;
  hearAgent(heard: (chatId: Id, e: ProviderEvent) => void): void {
    this.heard = heard;
    for (const c of this.all()) c.hearAgent(heard);
  }
  stopAgent(chatId: Id): void {
    for (const c of this.all()) c.stopAgent(chatId);
  }

  onEngineExit(cb: () => void): () => void {
    this.exits.add(cb);
    const stop = this.base.onEngineExit(cb);
    return () => {
      this.exits.delete(cb);
      stop();
    };
  }
  get restartEngine(): (() => Promise<void>) | undefined {
    if (!this.base.restartEngine) return undefined;
    // Those that stopped, whichever project is shown.
    return async () => {
      for (const client of [...this.dead]) {
        await client.restartEngine?.();
        this.dead.delete(client);
      }
    };
  }

  async pickNewProjectsFolder(): Promise<void> {
    this.newFolder = (await this.host.pickNewProjectsFolder()) ?? this.newFolder;
  }
  async resetNewProjectsFolder(): Promise<void> {
    await this.host.resetNewProjectsFolder();
    this.newFolder = null;
  }
  pickProjectFolder(): Promise<string | null> {
    return this.host.pickProjectFolder();
  }
  folderProblem(folder: string, name: string): Promise<FolderProblem | null> {
    return this.host.folderProblem(folder, name);
  }
  async useForNewProjects(folder: string): Promise<void> {
    if (keyOf(folder) === keyOf(this.workspace)) return this.resetNewProjectsFolder();
    await this.host.useForNewProjects(folder);
    this.newFolder = folder;
  }
  get newProjectsElsewhere(): boolean {
    return this.newFolder !== null;
  }

  private all(): DesktopEngineClient[] {
    return [this.base, ...[...this.live.values()].map((f) => f.client)];
  }
  signedInAnew(provider: "claude" | "codex"): void {
    for (const c of this.all()) c.signedInAnew(provider);
  }
  close(): void {
    this.looks?.stop();
    for (const c of this.all()) c.close();
  }
}

/**
 * One client over all of them. What Projects doesn't answer itself goes to the client of the project named first in the
 * call, or to the workspace's.
 */
export function withProjectsAnywhere(base: DesktopEngineClient, workspace: string, open: (folder: string) => Promise<DesktopEngineClient>, host: ProjectsHost, newFolder: string | null, looks?: HomeLooks): TomadaClient {
  const projects = new Projects(base, workspace, open, host, newFolder, looks);
  return new Proxy(projects, {
    has: (target, prop) => prop in target || prop in base,
    get(target, prop) {
      if (prop in target) {
        const own: unknown = Reflect.get(target, prop, target);
        return typeof own === "function" ? own.bind(target) : own;
      }
      const value: unknown = Reflect.get(base, prop, base);
      if (typeof value !== "function") return value;
      return (...args: unknown[]) => {
        const at = isElsewhere(args[0]) ? target.at(args[0]) : null;
        if (!at) return value.apply(base, args) as unknown;
        const { client } = at.folder;
        const result = (Reflect.get(client, prop, client) as (...a: unknown[]) => unknown).apply(client, [at.id, ...args.slice(1)]);
        if (result instanceof Promise) {
          at.folder.busy++;
          const done = () => void at.folder.busy--;
          result.then(done, done);
        }
        return result;
      };
    },
  }) as unknown as TomadaClient;
}
