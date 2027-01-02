import type { FeedbackSent, Sharing } from "../domain/sharing";
import type { EditOp, SettingsPatch } from "../domain/edits";
import type { FilmFormat } from "../domain/sceneEdits";
import type { TimedWord } from "../domain/captions";
import type { HistoryPage } from "../domain/history";
import type { LiveTransport } from "../live/engine";
import type { EnginePicture } from "./engine/engineClient";
import type { FilmPlace } from "../domain/scenes";
import type { PreviewAudio, PreviewPin } from "./engine/previewAudio";
import type { Answers, ProviderEvent, Reply } from "../../agent-host/events";
import type { AgentConnection, AgentModel, ChatMessage, Id, MediaAsset, Project, RecentProject, Sequence } from "../domain/types";
import type { FilmVersion, VersionNews } from "../domain/versions";

export interface ImportResult {
  imported: MediaAsset[];
  rejected: { name: string; reason: string }[];
}

/** A sequence after an edit or history step, with the history state behind the boundary. */
export interface NewProject {
  name: string;
  folder: string;
  settings?: Omit<SettingsPatch, "title">;
}

/** One of the chat's two programs on this computer. `signedIn` is null when it didn't say. */
export interface ChatProgram {
  installed: boolean;
  signedIn: boolean | null;
  /** What starts it in a new window for typing, to put its arguments after. */
  run?: string | null;
  /** Too old for the setup: it needs an update first. */
  old?: boolean;
}

/** Why a project can't be made in a folder: it isn't there, takes no files, or has one of that name. */
export type FolderProblem = "gone" | "unwritable" | "taken";

export interface EditResult {
  sequence: Sequence;
  canUndo: boolean;
  canRedo: boolean;
  /** What Undo would take back, when the client knows (the engine's edit label). */
  undoLabel?: string;
  /** This edit is the one that ended Redo: what waited for it can be brought back (`bringBack`). */
  endedRedo?: boolean;
  /** What an undo took back, whether someone else than the person made it, and how many texts and graphics went with it. */
  undone?: { label?: string; agent: boolean; layers?: number };
  /**
   * Bringing it back made everything as it was at a step: which one, whether that took edits out of the film, and how
   * many edits were made again on top of it, as a second step.
   */
  wentBack?: { to: string; tookOut: boolean; then?: number };
  /** Going to a step was one Redo: it made no step of its own. */
  redone?: boolean;
  /** What was brought back, by the name of its step or how many there were. */
  brought?: string;
  /** Only this app holds the change: no revision was made, and there is nothing of it to undo. */
  local?: boolean;
  /** False when the edit changed nothing, so no undo step was recorded. */
  changed?: boolean;
  /** Every asset again, when the frame rate moved: durations are in frames of the sequence's rate. */
  media?: MediaAsset[];
  /** What the engine changed beyond what was asked, in its words: shown under Details on the edit's toast. */
  notes?: string[];
}

/**
 * Things a client may or may not do. Edit ops are named by their type. The UI
 * keeps unsupported ones visible but unavailable, with the client's reason.
 */
export type Capability = EditOp["type"] | "blend" | "sharing" | "redo" | "importFiles" | "createFromFiles" | "importPaths" | "export" | "transcribe" | "exportSettings" | "exportProject" | "captionFont" | "captionLook" | "spokenWord" | "heldKeys";

/** What this device can transcribe with (18B): languages, whether it can detect one, and its local speech model. */
export interface CaptionSetup {
  languages: { code: string; label: string }[];
  detect: boolean;
  /** Absent: no model to install. `bytes` is the download size before it's installed. */
  model?: { installed: boolean; bytes: number };
}

/** Where a transcription has got (18H). Times are seconds of audio; absent while the total isn't known. */
export interface TranscribeProgress {
  phase: "preparing" | "loading" | "transcribing" | "finalizing";
  processed?: number;
  total?: number;
}

/** Timed words in project seconds, in order, or no speech heard. Failure throws. */
export type TranscribeResult = { words: TimedWord[] } | { noSpeech: true };

/**
 * How a video is exported (20): its size, rate, bitrate and what goes with the picture. A missing field means
 * the project's own (its size, its frame rate).
 */
export interface ExportSettings {
  width: number;
  height: number;
  fps: number;
  format: "mp4-h264";
  bitrateMbps: number;
  audio: "aac-stereo" | "none";
  captions: "off" | "burn";
}

/** How near a video's picture comes to the film, and so how big its file is (contract 0.60.0). Left out, it is standard. */
export type ExportQuality = "draft" | "standard" | "high";

/** A finished Editable project copy (20): a folder with the project, its whole history and its original media. */
export interface ProjectCopyResult {
  path: string;
  bytes: number;
  /** Names of media whose original is gone and that no version uses now: the copy is made without them. */
  leftOut?: string[];
}

/** An original a copy needs that isn't there, or isn't the file that was imported. A refused copy's error lists them as `originals`. */
export interface LackingOriginal {
  assetId: Id;
  changed: boolean;
}

/** How far an export has got: a percent, and the engine's words for what it's doing ("drawing frames"). */
export interface ExportProgress {
  percent: number;
  stage: string;
}

export interface ExportResult {
  /** Absolute path of the file written. */
  path: string;
  /** Its file name, e.g. "First cut.mp4". */
  fileName: string;
  /** Path relative to the workspace root, e.g. "exports/First cut.mp4". */
  relativePath: string;
  frames: number;
  /** Length of the exported video in seconds. */
  seconds: number;
  width: number;
  height: number;
  /** How long the render took. */
  elapsedMs: number;
  /** The engine's notes about the render, as it wrote them. */
  warnings: string[];
  /** Of one asked for with `fast`: whether the graphics card made it. If not, it was made as usual. */
  fast?: boolean;
}

export interface AgentSendResult {
  delivered: boolean;
  /** Shown to the user when not delivered. */
  reason?: string;
}

/**
 * The single boundary between the desktop UI and Tomada. The browser build uses
 * the deterministic fixture client; the desktop build will swap in a client
 * that talks to the local app server (same contract the MCP endpoint exposes).
 * UI code must only depend on this interface.
 */
/** A picture of a part of the frame, and the canvas pixels it covers. */
export interface FramePart {
  url: string;
  region: { x: number; y: number; width: number; height: number };
}
/** A frame in parts: laid over each other they are the frame. */
export interface FrameParts {
  /** The whole frame without the layers and without all that is drawn over them. */
  rest: string;
  /** What goes over it, lowest first, see-through around it: the layers (`moves`), and what lies between and over them. */
  runs: (FramePart & { moves: boolean })[];
}

/** What another project would be as a scene of this one, read without opening it for changes. */
export interface ProjectFit {
  /** How long it is. */
  seconds: number;
  layers: number;
  clips: number;
  sounds: number;
  /** The level of its whole mix in dB, when it has one: as a scene it plays at that. */
  gainDb?: number;
  /** By how many seconds it runs past its target length, when it does. Nothing is cut. */
  over?: number;
  /** Its effects that this computer doesn't draw until the person allows them. */
  effects?: string[];
  /** What would have to be copied for it. */
  copies?: FootageCopy[];
  /** Bytes the film's drive has room for. Absent: not known. */
  room?: number;
  /** Its size and rates. Absent: a still picture. */
  format?: FilmFormat;
  /** Why it can't come in, in a sentence; null when it can. */
  why: string | null;
  /** The same for a film that has its size and rates. */
  whyElse: string | null;
}

/** A file a project plays that isn't in reach of this film: it is copied into the film's folder when the project comes in. */
export interface FootageCopy {
  hash: string;
  name: string;
  /** Whole, as the engine reads it. Nothing has looked at it while it isn't `allowed`. */
  path: string;
  bytes: number;
  /** Not in the project's own folder: the person is asked. */
  elsewhere: boolean;
  network: boolean;
  allowed: boolean;
}

/** A project that stays out because a file it plays couldn't be copied, and why, in a sentence. */
export interface FootageLeft {
  file: string;
  why: string;
}

/** A step made elsewhere, by its revision, and what its maker calls itself. */
export interface BroughtStep {
  revision: number;
  author: string;
  /** The scene it was made in. Absent: in the film. */
  scene?: Id;
}

/** A film's review notes as they are on the disk (domain/review.ts). */
export interface ReviewLook {
  /** The film's file and the notes' folder, as the system writes them. */
  film: string;
  folder: string;
  /** Names what is in `notes.json`; null when there is none yet. */
  stamp: string | null;
  /** Its text; null for the one that is known. */
  text: string | null;
  /** The answers of agents that were waited for and are there, by their file's name. */
  answers: Record<string, string>;
}

export interface TomadaClient {
  /** "demo" is surfaced in the UI so nobody mistakes fixtures for real work. */
  readonly mode: "demo" | "engine";
  /** Where New project saves by default, as shown to the user and passed back to createProject. */
  readonly defaultFolder: string;

  /** Null when supported; otherwise a short reason shown with the unavailable control. */
  unsupported(cap: Capability): string | null;
  /**
   * Like `unsupported`, for one specific edit when the answer depends on its target
   * (the engine can only delete the edge tracks). Optional: absent means `unsupported(op.type)` decides.
   */
  unsupportedEdit?(op: EditOp, seq: Sequence): string | null;

  /** Every version of the project's film, main first, as last heard. A version's project has an id of its own (domain/versions.ts). */
  versions?(projectId: Id): FilmVersion[];
  /** `heard` for each version that is made, renamed or changed, by anyone, while the project is watched. */
  watchVersions?(projectId: Id, heard: (news: VersionNews) => void): () => void;
  /** A new version that begins as this one is shown: its id, to open. */
  createVersion?(projectId: Id, title: string): Promise<Id>;
  renameVersion?(projectId: Id, title: string): Promise<void>;
  /** One step on this version that makes everything as in the version `name`. Null when both are alike. */
  useVersion?(projectId: Id, name: string): Promise<EditResult | null>;

  /**
   * The project the app shows now (null on Home). The desktop app reports it, with the revision shown, in its
   * session record so agents' engines can find "the project I have open". Absent: nothing is reported.
   */
  showing?(projectId: Id | null): void;

  /** Desktop app: ask for the folder new projects go to (defaultFolder), or go back to the workspace. */
  pickNewProjectsFolder?(): Promise<void>;
  /** What is sent to us from here. Where `unsupported("sharing")` has a reason, nothing is and there is nothing to choose. */
  sharing?(): Promise<Sharing>;
  setSharing?(patch: Partial<Pick<Sharing, "usage" | "feedback" | "told">>): Promise<Sharing>;
  feedbackSent?(): Promise<FeedbackSent>;
  /** The models an answer in the chat came from, for the counts. The engine keeps only names it knows. */
  modelsUsed?(models: readonly string[]): void;
  resetNewProjectsFolder?(): Promise<void>;
  /** Desktop app: ask for the folder of one new project. Null when cancelled. */
  pickProjectFolder?(): Promise<string | null>;
  /** Desktop app: why a project called `name` can't be made in `folder`; null when it can. */
  folderProblem?(folder: string, name: string): Promise<FolderProblem | null>;
  /** Desktop app: new projects go to `folder`, picked just now, from here on. */
  useForNewProjects?(folder: string): Promise<void>;
  /** Whether defaultFolder is one the user chose. */
  readonly newProjectsElsewhere?: boolean;

  /**
   * Engine mode, desktop app: scheduled preview audio (decisions 0046, 0047). The preview engine and the pin of the
   * project as this client shows it, hearing `tracks` (app track ids; undefined for all, [] for none). Null when this
   * client can't, or the project isn't open. Absent: preview sound plays through media elements.
   */
  previewAudio?(projectId: Id, tracks?: Id[]): { engine: PreviewAudio; pin: PreviewPin } | null;
  /** The same of an open scene, with what the film around it plays at `place` in place of its own sound. `tracks`: the film's. */
  previewFilm?(projectId: Id, place: FilmPlace, tracks?: Id[]): { engine: PreviewAudio; pin: PreviewPin } | null;

  /**
   * Engine mode, desktop app: the engine's own picture of the project as this client shows it, for what the viewer
   * can't draw itself. Null when this client can't, or the project isn't open.
   */
  enginePicture?(projectId: Id): EnginePicture | null;
  /** Desktop app: keep the engine's picture `url` of `frame` as this project's on Home. */
  keepPicture?(projectId: Id, url: string, frame: number, signal: AbortSignal): Promise<void>;

  /** Desktop app, behind a switch: start the engine that draws the live preview of a project (live/engine.ts). Absent: there is none. */
  liveEngine?: ((projectId: Id) => Promise<LiveTransport>) | undefined;
  /** How many films have taken the place of the one that was first in this project's file, as far as was read. */
  filmsAt?(projectId: Id): number;
  /** What that engine is to open and draw: the project's file from its root, and the revision shown. Null when the project isn't open, or its files aren't all allowed. */
  /** Whether the film of the project at the path `file` can be a scene of this one. */
  projectFits?(projectId: Id, file: string): Promise<ProjectFit>;
  /** Before projectFits, where that needs the app's leave. False: it is on another computer, which hears nothing of this unless it was `ticked`. */
  lookAtProject?(projectId: Id, file: string, ticked: boolean): Promise<boolean>;
  /** Let the engine read `paths` of what the project at `file` plays (ProjectFit.copies), for bringing it in. */
  allowFootage?(projectId: Id, file: string, paths: string[]): Promise<void>;
  /** These won't come in, or not now: nothing of them may be read any more. */
  letGoProjects?(projectId: Id, files: string[]): Promise<void>;
  /** Copy what these projects play into the film's folder, as one. The film doesn't change by it, and edits don't wait. Resolves to those that stay out. */
  copyFootage?(projectId: Id, files: string[], options: { signal: AbortSignal; onProgress: (p: ExportProgress) => void }): Promise<FootageLeft[]>;
  /** The projects are in (`keep`), or are not: then the copies go again. Resolves to the media that went. */
  footageDone?(projectId: Id, keep: boolean): Promise<Id[]>;
  /** A small picture of a scene of the film, as `stamp` names what is in it (FilmScene). Null when there is none to have. */
  scenePicture?(projectId: Id, scene: Id, stamp: string, signal?: AbortSignal): Promise<string | null>;
  livePicture?(projectId: Id): { /** The scene that is shown alone; absent for the film. */ sequence?: string; project: string; revision: number; /** Goes up when another film takes the file's place. */ copy?: number } | null;

  /** Where a text or graphics layer's ink is in a timeline frame, in canvas pixels; null when it draws nothing there. */
  layerBox?(projectId: Id, layerId: Id, frame: number): Promise<{ x0: number; y0: number; x1: number; y1: number; mid?: { x: number; y: number } } | null>;
  /** The same for all that shows in a frame, in one question (docs/engine-process.md, Editing by hand): what isn't in it draws nothing there. Null when this engine can't. */
  layerBoxes?(projectId: Id, frame: number): Promise<Map<Id, { x0: number; y0: number; x1: number; y1: number; mid?: { x: number; y: number } }> | null>;
  /** A frame taken apart round some layers, so that they can follow a hand before the engine has drawn anything. Null when this engine can't. */
  frameParts?(projectId: Id, layerIds: Id[], frame: number, signal?: AbortSignal): Promise<FrameParts | null>;
  /** The point a layer turns about (`mid` of its box), where it rests, in canvas pixels, also while it isn't on screen; null when that isn't known. */
  layerMiddle?(projectId: Id, layerId: Id): Promise<{ x: number; y: number } | null>;

  /** The materials of the models in a 3D scene, by the thing they are of: their names, and the colours the files give them. */
  sceneMaterials?(projectId: Id, layerId: Id): Promise<Map<string, { name: string; color: string }[]>>;

  /** Let this computer draw the effect files that came with this project (engine 0.39.0). Only on the person's word. */
  allowEffects?(projectId: Id): Promise<void>;

  listRecents(): Promise<RecentProject[]>;
  /**
   * Desktop app: look into a project whose card is `wanted`, without opening it, and give the card anew. One at a time,
   * and all of it stops when a project is opened. Null when it was stopped, or `signal` ended before its turn came.
   */
  lookAtRecent?(recent: RecentProject, signal: AbortSignal): Promise<RecentProject | null>;
  removeRecent(id: Id): Promise<void>;
  restoreRecent(recent: RecentProject): Promise<void>;

  /** A new project; `settings` are its canvas, rates and target (group 23), each left at the default when absent. */
  createProject(input: NewProject): Promise<Project>;
  /** `quick`: show it before its files have been looked for; `lookAgain` then has its media as it is. */
  openProject(id: Id, options?: { quick?: boolean }): Promise<Project>;
  /** Home's native pickers, giving paths: [] or null when cancelled. Absent (demo): the browser's file inputs. */
  pickMediaPaths?(): Promise<string[]>;
  pickProjectPath?(): Promise<string | null>;
  /** Projects to bring in as scenes, several at once. They aren't opened, and don't come into Recent. */
  pickProjectPaths?(): Promise<string[]>;
  /** The project a file is, for openProject; null for one outside the workspace, which this app can't open. */
  projectAt?(path: string): Id | null;
  /** Show the workspace folder in the file manager. */
  showWorkspace?(): Promise<void>;
  /** Start a project from dropped or chosen files. */
  createProjectFromFiles(files: File[]): Promise<{ project: Project; result: ImportResult }>;

  importFiles(projectId: Id, files: File[]): Promise<ImportResult>;
  /** Engine mode: import files by native absolute path (from the OS file dialog). */
  importPaths?(projectId: Id, paths: string[]): Promise<ImportResult>;
  /** Desktop app: choose files in the native dialog and import them. Null when cancelled. */
  pickAndImport?(projectId: Id): Promise<ImportResult | null>;
  /**
   * Desktop app: import files dropped from the OS, by absolute path. The one
   * entry point for dropped files, so a faster import pipeline can replace its body.
   */
  importDroppedPaths?(projectId: Id, paths: string[]): Promise<ImportResult>;
  /**
   * Desktop app: copy a file this app can't read (outside the workspace) into it and relink the asset there. Like
   * locateMedia, resolves to the asset now linked: a file with other contents comes back as new media (another id).
   */
  /**
   * The person's answer to "Allow these files?", for media outside the project's folder (MediaAsset.asks). Resolves to
   * the project's media after it, and why the answer holds only until the app closes, if so. Only on their word.
   */
  answerOutsideMedia?(projectId: Id, assetIds: Id[], allow: boolean): Promise<{ media: MediaAsset[]; note: string | null }>;
  /** The project's media again, for files that were still being looked for (MediaAsset.looking). */
  lookAgain?(projectId: Id): Promise<MediaAsset[]>;
  copyMediaIn?(projectId: Id, assetId: Id): Promise<MediaAsset>;
  /** Desktop app: choose where a missing file is now and relink the asset to it. Null when the dialog was cancelled. */
  locateMedia?(projectId: Id, assetId: Id): Promise<MediaAsset | null>;
  /** `label` is the imperative name the engine keeps for Undo ("Delete street.mov"). */
  applyEdit(projectId: Id, op: EditOp, label?: string): Promise<EditResult>;
  /** History is owned behind the boundary; Ctrl+Z targets the latest edit regardless of author. Null when there's nothing to step to. */
  undo(projectId: Id): Promise<EditResult | null>;
  redo(projectId: Id): Promise<EditResult | null>;
  /** historyState once the project's whole history has been read, in the background: more may be left to redo than was known. */
  readHistory?(projectId: Id): Promise<Pick<EditResult, "canUndo" | "canRedo" | "undoLabel">>;
  /** Make the undone steps a new edit put out of Redo's reach again, as one step on top of it. Null when there are none.
   * `keep`: only what leaves every later edit in the film. */
  bringBack?(projectId: Id, keep?: boolean): Promise<EditResult | null>;
  /** The film's steps, the newest first, a page at a time: `before` is the last page's `next`. Absent: no History. */
  historyPage?(projectId: Id, before?: number): Promise<HistoryPage>;
  /** Make everything as it was right after a step, as one new step, or by Redo when that makes just this one again. Null when it is like that already. */
  goTo?(projectId: Id, step: number): Promise<EditResult | null>;
  historyState(projectId: Id): Promise<Pick<EditResult, "canUndo" | "canRedo" | "undoLabel">>;
  /**
   * Engine mode: whether the project's head moved past what this client last
   * handed out, because another client (an agent) edited it. A cheap read that
   * changes nothing this client holds. Absent: changes elsewhere aren't watched.
   */
  changedElsewhere?(projectId: Id): Promise<boolean>;
  /** The steps the last openProject brought that this client hadn't shown, and who made each. Undefined when that isn't known of every one. */
  broughtBy?(projectId: Id): BroughtStep[] | undefined;
  /**
   * Engine mode: be told at once when the project changes elsewhere, instead of asking changedElsewhere on a timer.
   * `changed` says something arrived (call changedElsewhere, then openProject); `ended` says notices stopped and
   * polling takes over. Returns stop. Absent: poll.
   */
  watchChanges?(projectId: Id, changed: () => void, ended: () => void): () => void;
  /** Engine mode: be told at once when the app's own engine stops on its own (killed, crashed). Returns stop. */
  onEngineExit?(cb: () => void): () => void;
  /** Engine mode: start the app's engine again after it stopped; open projects must be opened again. Absent: can't. */
  readonly restartEngine?: (() => Promise<void>) | undefined;
  /**
   * Engine mode: render the whole sequence, as it is now, to an MP4 in the
   * workspace's exports folder. Resolves when the file is written. `signal`
   * cancels it where the client can (canCancelExport), leaving no file.
   */
  exportVideo?(
    projectId: Id,
    options?: { signal?: AbortSignal; onProgress?: (p: ExportProgress) => void; name?: string; settings?: ExportSettings; quality?: ExportQuality; fast?: boolean },
  ): Promise<ExportResult>;
  /** Whether `fast` of exportVideo, in standard quality, works for this project on this computer: its graphics card is tried. No for a film larger than 1080p. */
  canExportFast?(projectId: Id): Promise<boolean>;
  /** Whether exportVideo can be cancelled, and edits go on while it renders. */
  readonly backgroundExport?: boolean;
  /**
   * Where exports go, folder by folder as the user reads it ("Documents", "Tomada", "exports"), and where an Editable
   * project copy goes. Empty when it isn't known. `path` is that folder's whole path.
   */
  exportFolders?(projectId: Id): { video: string[]; project: string[]; path?: string };
  /** Editable project (20): how big a copy would be, from its original media. */
  projectCopySize?(projectId: Id): Promise<number>;
  /**
   * Editable project (20): copy the project, every version and its history, and its original media into a new folder;
   * no chats or credentials. `signal` cancels it, leaving nothing. With backgroundExport, edits go on meanwhile.
   */
  exportProject?(projectId: Id, folderName: string, options?: { signal?: AbortSignal; onProgress?: (p: ExportProgress) => void }): Promise<ProjectCopyResult>;
  /** The film's review notes. `known`: the stamp of those this app has; `waiting`: the names of answers to look for. Absent: no Review. */
  reviewLook?(projectId: Id, known: string | null, waiting: string[]): Promise<ReviewLook>;
  /** Writes them, and resolves to their new stamp; null when somebody else wrote since `base`, and nothing was written. */
  reviewWrite?(projectId: Id, base: string | null, text: string): Promise<string | null>;
  /** Keeps a picture of a note under `stills/`. */
  reviewPicture?(projectId: Id, name: string, jpeg: Blob): Promise<void>;
  /** Where the page finds one, by its path in the notes' folder. */
  reviewPictureUrl?(projectId: Id, path: string): string;
  /** Play a written video in its app, or show a written file or folder in its folder. Absent: this client can't. */
  openPath?(path: string): Promise<void>;
  revealPath?(path: string): Promise<void>;

  /** Captions (18): what this device can transcribe with. Absent: no transcription here. */
  captionSetup?(projectId: Id): Promise<CaptionSetup>;
  /** Fetch the local speech model, reporting bytes received; `signal` cancels it. Audio never leaves the device. */
  downloadCaptionModel?(options: { onProgress?: (bytes: number) => void; signal?: AbortSignal }): Promise<void>;
  /**
   * Transcribe one audio track, as the timeline plays it (trims, offsets and gaps resolved to project time), on this
   * device. `signal` cancels it, rejecting with an AbortError.
   */
  transcribe?(projectId: Id, request: { trackId: Id; language: string }, options: { onProgress?: (p: TranscribeProgress) => void; signal?: AbortSignal }): Promise<TranscribeResult>;

  /** The agent the editor can use for a project: the providers installed, as models. */
  agentConnection(projectId?: Id): Promise<AgentConnection>;
  /** Desktop app: whether Claude Code or Codex is on this computer, and signed in. Needs no project. Absent: the chat can't be set up here. */
  chatProgram?(provider: "claude" | "codex"): Promise<ChatProgram>;
  /** The models a provider offers this user (its own list); null when it couldn't say. */
  agentModels?(projectId: Id, provider: "claude" | "codex"): Promise<AgentModel[] | null>;
  /** One agent turn: its events stream to `onEvent` until `turn.done`, and it resolves after. Not delivered: no events. */
  sendAgentMessage(projectId: Id, chatId: Id, message: ChatMessage, model: { id: string; effort?: string }, onEvent: (e: ProviderEvent) => void): Promise<AgentSendResult>;
  /** Codex's own sandbox on Windows: whether it is there, or `setUp`, which Windows asks the person about. */
  codexSandbox?(projectId: Id, setUp: boolean): Promise<{ state: "none" | "needed" | "ready" | "failed"; error?: string }>;
  /** The person signed in to it, maybe with another account: open chats use that from their next request on. */
  signedInAnew?(provider: "claude" | "codex"): void;
  /** Answers an agent's `approval.needed`. */
  approveAgent?(chatId: Id, approvalId: string, reply: Reply): void;
  /** Answers an agent's `question.needed`. */
  answerAgent?(chatId: Id, approvalId: string, answers: Answers): void;
  /** Ends one thing the chat's agent left running (`background`). */
  endForAgent?(chatId: Id, taskId: string): void;
  /** Hears what agents do outside a request: a turn one begins by itself, and what it left running. */
  hearAgent?(heard: (chatId: Id, e: ProviderEvent) => void): void;
  /** Stops the chat's turn; it ends with `turn.done` interrupted. */
  stopAgent?(chatId: Id): void;
}
