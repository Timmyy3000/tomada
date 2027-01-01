import { sharingSaved } from "./sharing";
import { partNamed, partsOf } from "../domain/parts";
import { ROW_SCALE } from "../features/timeline/timelineMath";
import { HandChanges, type LayerPatch } from "../domain/layerEdits";
import { tookBack, wentBackText } from "./tookBack";
import { createContext, useContext } from "react";
import { isPalette, type Palette } from "../features/settings/palettes";
import { safeFileName } from "../adapter/host/paths";
import { createStore, useStore, type StoreApi } from "zustand";
import type { Answers, ProviderEvent, Reply } from "../../agent-host/events";
import { modelName } from "../../agent-host/modelName";
import { ownDefault } from "../adapter/agent";
import type { BroughtStep, ChatProgram, TomadaClient } from "../adapter/client";
import { useLayout } from "../app/layout/store";
import type { Capability, EditResult, ExportProgress, ExportQuality, ExportResult, ExportSettings, ImportResult, LackingOriginal, NewProject, ProjectCopyResult, ProjectFit, TranscribeProgress } from "../adapter/client";
import { agentReply, agentWorking, applyAgentEvent } from "../domain/agent";
import { assetOf } from "../domain/clips";
import { clipName } from "../domain/clips";
import { apartProblem, chosenFor, formatOf, formatProblem, isEmpty, makeProblem, placeImports } from "../domain/sceneEdits";
import { beyond, EMPTY_SECONDS, filmHere, filmVoice, filmProject, soundRowFor, unheard, type PlacedScene, newSceneAt, planScene, roomSays, sceneLock, sceneName, scenesIn, wholeFilm, type SceneOp } from "../domain/scenes";
import { fileOf, filmOf, MAIN, sceneId, sceneOf, titleOf, versionId, versionOf, type FilmVersion, type VersionNews } from "../domain/versions";
import { whoName, whoOf } from "../domain/history";
import { handsOff } from "./handsOff";
import { audioStamp, captionTrack, cuesFromWords } from "../domain/captions";
import { follow, type Layer } from "../domain/layers";
import { ROLE_LABEL } from "../features/timeline/trackStyle";
import { plainError } from "../adapter/engine/errors";
import { bytesOf } from "../features/export/exportMath";
import { clampFrame, formatCompact } from "../domain/time";
import { cutOf, droppedTransitions, transitionsOf } from "../domain/transitions";
import { rateValue, sequenceDuration, withLinked, type EditOp, type SettingsPatch } from "../domain/edits";
import { insertOps, placeAssetsOps } from "../features/timeline/editMath";
import type {
  AgentConnection,
  AgentModel,
  Chat,
  ChatMessage,
  ContextReference,
  SceneName,
  Effect,
  Keyframe,
  KeyTarget,
  Transition,
  Frames,
  Id,
  Project,
  RecentProject,
  SaveState,
  MediaAsset,
  Sequence,
} from "../domain/types";

export type Theme = "system" | "light" | "dark";
/** A page of Settings (24): Edit → Settings…, Ctrl+, or Home's gear. */
export type SettingsPage = "general" | "shortcuts" | "providers" | "monitoring" | "privacy" | "about" | "project";

/** Whether the chat can use this one now, as far as is known: what Settings and the chat's setup go by. */
export function chatWorks(s: Pick<EditorStore, "agentProviders" | "programs" | "connection">, id: AgentProviderId): boolean {
  const { connected, signedOut } = s.agentProviders[id], program = s.programs[id];
  // Codex says that it isn't signed in where it runs on a key or gateway of the person's own.
  const own = id === "codex" && !!s.connection?.models.some((m) => m.ownKey);
  return connected && !signedOut && (program?.installed ?? s.connection?.installed?.[id]) !== false && (program?.signedIn !== false || own);
}

/** The appearance and the colour theme chosen in Settings, kept across launches, each on its own (24A). */
export const THEME_KEY = "tomada.theme";
export const PALETTE_KEY = "tomada.palette";
const saved = (key: string): string | null => {
  try {
    return globalThis.localStorage?.getItem(key) ?? null;
  } catch {
    return null;
  }
};
const save = (key: string, value: string) => {
  try {
    globalThis.localStorage?.setItem(key, value);
  } catch {
    // Storage refused: the choice still applies for this session.
  }
};
/** The film files were being copied for when Tomada ended: the next start says that nothing came of it. */
const COPYING_KEY = "tomada.copying";
const copyingStopped = (film: string) => `Copying into ${film} was stopped. Nothing was brought in.`;
const ROW_KEY = "tomada.rows.";
/** Whether the film is heard in its scenes. Once it was offered there is an answer, also when none was given. */
const HEAR_KEY = "tomada.hearFilm.";
/** The version of each film that was open last. */
export const VERSION_KEY = "tomada.version.";
const savedRows = (project: Id) => {
  const scale = Number(saved(ROW_KEY + project));
  return scale >= ROW_SCALE.min && scale <= ROW_SCALE.max ? scale : 1;
};
/** The in-app agent's providers (decision 0041). Each is used only once connected in Settings (24B), kept across launches. */
export type AgentProviderId = "claude" | "codex";
export const PROVIDERS_KEY = "tomada.providers";
/** The first start was skipped. */
export const FIRST_KEY = "tomada.firstStart";
export type AgentProviders = Record<AgentProviderId, { connected: boolean; signedOut: boolean }>;
function savedProviders(): AgentProviders {
  let on: Partial<Record<AgentProviderId, unknown>> = {};
  try {
    on = JSON.parse(saved(PROVIDERS_KEY) ?? "{}") ?? {};
  } catch {
    // Unreadable: nothing connected.
  }
  return { claude: { connected: on.claude === true, signedOut: false }, codex: { connected: on.codex === true, signedOut: false } };
}
/** The provider a model id belongs to ("claude:opus", "codex:default"). */
export const providerOf = (modelId: string | null): AgentProviderId | null => (modelId?.startsWith("claude") ? "claude" : modelId?.startsWith("codex") ? "codex" : null);
/** The exact model an id names: "claude-opus-5-6" of "claude:claude-opus-5-6". None for a provider's own default. */
const exactModel = (modelId: string): string | undefined => (/:default$/.test(modelId) ? undefined : /^\w+:(.+)$/.exec(modelId)?.[1]);

/** The model and effort the user chose, kept across launches. `label` names it until its provider's list has come. */
export const MODEL_KEY = "tomada.agentModel";
interface ModelChoice {
  id: string;
  label: string;
  effort: string | null;
}
function savedModel(): ModelChoice | null {
  try {
    const m = JSON.parse(saved(MODEL_KEY) ?? "null") as Partial<ModelChoice> | null;
    // Named anew: an older version kept the provider's own spelling.
    return m && typeof m.id === "string" && typeof m.label === "string" && providerOf(m.id) ? { id: m.id, label: modelName(m.label, exactModel(m.id)), effort: typeof m.effort === "string" ? m.effort : null } : null;
  } catch {
    return null;
  }
}
/** `media` with what was just linked: one that was there already can have been missing, and be found by this. */
const withMedia = (media: MediaAsset[], linked: MediaAsset[]): MediaAsset[] => {
  const now = new Map(linked.map((m) => [m.id, m]));
  const was = media.map((m) => now.get(m.id) ?? m);
  for (const m of media) now.delete(m.id);
  return [...was, ...now.values()];
};
/** Each provider's own list, once it has come. */
/** How often an answer being written is shown anew. */
const AGENT_TEXT_MS = 50;

type ModelCatalog = Partial<Record<AgentProviderId, AgentModel[]>>;
/**
 * The models the composer offers: those of connected providers, by provider. Without its list a provider offers its
 * own default, and the models the user had chosen (saved, and in this film), which only a list can say is gone. A catalog not from the agent
 * host (demo) is shown as it is.
 */
export function agentView(all: AgentConnection, providers: AgentProviders, catalog: ModelCatalog = {}, ...choices: (Pick<ModelChoice, "id" | "label"> | null | undefined)[]): AgentConnection {
  if (!all.installed) return all;
  const models = all.models.flatMap((own) => {
    const p = providerOf(own.id);
    if (!p) return [own];
    if (!providers[p].connected) return [];
    const theirs = choices.filter((c, i) => !!c && c.id !== own.id && providerOf(c.id) === p && choices.findIndex((o) => o?.id === c.id) === i) as Pick<ModelChoice, "id" | "label">[];
    const kept = theirs.map((c) => ({ id: c.id, label: c.label, provider: own.provider, efforts: [], ...(exactModel(c.id) ? { detail: exactModel(c.id)! } : {}) }));
    return catalog[p] ?? [own, ...kept];
  });
  return { ...all, status: models.length ? "connected" : "disconnected", models };
}

function savedTheme(): Theme {
  const t = saved(THEME_KEY);
  return t === "light" || t === "system" ? t : "dark";
}
function savedPalette(): Palette {
  const p = saved(PALETTE_KEY);
  return isPalette(p) ? p : "default";
}
/** Kept for callers of setDockTab; panel placement lives in the layout store. */
export type DockTab = "agent" | "properties";
export type RailTool = "media" | "captions" | "effects" | "transitions" | "motion";
/** The tools whose picks show in the viewer before they are applied. */
const PREVIEWS: readonly RailTool[] = ["effects", "transitions", "motion"];
/** A cut or a dissolve picked while one of them is open brings its own forward. */
const toTransitions = (s: { railTool: RailTool }, picked: unknown) => (picked && PREVIEWS.includes(s.railTool) ? { railTool: "transitions" as const } : {});


export interface SourcePreview {
  assetId: Id;
  frame: Frames;
  markIn: Frames | null;
  markOut: Frames | null;
}

/** The editor's one transient action status (decision 0037): what the last action did, or why it was refused. */
/** Projects to bring in, in their order. */
type ScenesFrom = readonly { file: string; name: string; fit: ProjectFit }[];

export interface Toast {
  id: number;
  text: string;
  undoable: boolean;
  /** Offer Redo (after an undo that took a lot away), or to bring back what waited for Redo when this edit was made. */
  offer?: "redo" | "bringBack" | "hearFilm";
  /** Offer to open this version of the film (the engine's name for it), while `projectId` is open. */
  version?: string;
  /** The version the text names, where it doesn't offer to open it: when that gets another name, so does the text. */
  names?: string;
  /** The project the status's Undo, or its offer, acts on: it is there only while that project is open. */
  projectId?: Id;
  /** More text behind a Details disclosure: the engine's own words for a refusal, or where an export went. */
  detail?: string;
  /** What Details shows above `detail`. Default "The engine said:". */
  detailLabel?: string;
  /** Work in progress since this time (ms): the status shows elapsed time and stays until replaced. */
  startedAt?: number;
  /** The work in progress can be cancelled (cancelExport). */
  cancellable?: boolean;
  /** A recovery outcome (Copy into workspace, Locate…): live refresh's "Updated from agent" doesn't replace it. */
  keep?: true;
  /**
   * How an export or a project copy ended. It goes along to Home and into the next project, so it can't be lost by
   * leaving before it was read; it ends when it's dismissed or has faded in the editor.
   */
  outcome?: "ok" | "failed";
  /** The project a running export or copy, or its outcome, is from, and the words for it anywhere else: they name it. */
  from?: Id;
  elsewhere?: string;
}

/** Where `insertMedia` puts media. Omitted fields: the whole asset from its start, from V1 / A1. */
export interface InsertAt {
  start: Frames;
  sourceIn?: Frames;
  duration?: Frames;
  /** Track to try first, or "new" for a new row (drop on the ghost row). */
  target?: Id | "new";
}

/** What a video is asked for as. */
export interface ExportOptions {
  name?: string;
  settings?: ExportSettings;
  quality?: ExportQuality;
  fast?: boolean;
}

export interface EditorState {
  client: TomadaClient;

  /* App */
  screen: "home" | "editor";
  theme: Theme;
  palette: Palette;
  /** The open Settings page; null when Settings is closed. */
  settings: SettingsPage | null;
  /** The keyboard shortcuts sheet is open (? key, Help menu). */
  shortcuts: boolean;
  /** What Home does once it shows: "open" asks for a project file (File → Open project… in the editor). */
  /** What Home does once it shows: ask for a project, or open the one chosen. */
  homeIntent: "open" | { path: string } | null;
  /** The app's own engine: running, stopped on its own (the app says so at once), or starting again. */
  engine: { state: "up" } | { state: "down"; error?: string } | { state: "restarting" };
  /** Counts engine restarts, so what holds the old engine (the live-refresh watch) is set up again. */
  engineEpoch: number;
  recents: RecentProject[];
  /** Nothing was done here yet: Home asks what to do first. Never for someone who has opened a film or set up the chat. */
  firstStart: boolean;
  skipFirstStart(): void;
  homeError: string | null;
  lastImport: ImportResult | null;
  busy: string | null;
  /** An export is running. Only one at a time. */
  exporting: boolean;
  /** That export, or the last one: its project as it was then, and what was asked for. It goes on with another project open. */
  exportJob: { project: Project; asked: ExportOptions } | null;
  /**
   * Captions being made on this device (18H), or how the last attempt ended: no speech (18I) or a failure. It
   * outlives the panel closing, so reopening Text shows it again. Null: none.
   */
  captionJob: { trackId: Id; language: string; status: "running" | "noSpeech" | "failed"; progress: TranscribeProgress | null; error?: string } | null;
  /** The caption selected in the transcript, viewer and CC lane (18C). */
  selectedCueId: Id | null;
  /** The text and graphics layers selected: a word's, a drawing's or a whole group's (domain/layers.ts). */
  selectedLayerIds: Id[];
  /** Which bar of those layers is meant: a group with one thing in it, or that thing. Null: the innermost. */
  selectedLayerBar: string | null;
  /** Keys of the layer groups that are open on the timeline. */
  openLayerGroups: string[];
  /** The part of the film that is selected as one, by its name (domain/parts.ts); nothing else is then. */
  selectedPart: string | null;
  /** The part that is open: what is in it is selected and moved by itself. */
  openedPart: string | null;
  /** Every version of the open film, main first (domain/versions.ts). Empty where there are none to choose from. */
  versions: FilmVersion[];
  /** Those with something in them that the person hasn't seen, by the engine's names. */
  newsIn: Readonly<Record<string, "new" | "changed">>;
  /** Counts the films that took the place of the one on screen: a form filled in for the last one isn't this one's. */
  replaced: number;
  /** Counts revealSelection. */
  reveals: number;
  /** The film before and after the newest change from elsewhere, and its steps, as far as known. Set just before the film shows it. */
  landed: { from: Sequence; to: Sequence; steps: BroughtStep[] | undefined } | null;
  /** The running export's percent and stage, once the engine has said (contract 0.20.0). */
  exportProgress: ExportProgress | null;
  /** The Export dialog (20) is open. */
  exportOpen: boolean;
  /** The last export that finished in this project, for the dialog's done view (20). */
  lastExport: ExportResult | null;
  /** When the running export first said how far it had got: time left counts from here, across reopenings (20). */
  exportStartedAt: number | null;
  /** The Editable project copy being made or just made (20); it goes on with the Export dialog closed. */
  projectCopy: ProjectCopy | null;

  /* Project */
  project: Project | null;
  saveState: SaveState;
  canUndo: boolean;
  canRedo: boolean;
  /** What Undo would take back, when the client says (the engine's edit label). */
  undoLabel: string | null;
  toast: Toast | null;

  /* Selection (linked across media list, timeline, viewer, properties, agent) */
  selectedClipIds: Id[];
  selectedAssetId: Id | null;

  /* Playback */
  playTarget: "timeline" | "source";
  frame: Frames;
  playing: boolean;
  source: SourcePreview | null;
  expanded: boolean;

  /* Timeline view */
  zoom: number; // 1 = fit whole cut
  /** How tall the timeline's rows are, times their usual height. Kept for each project on this computer. */
  rowScale: number;
  snapping: boolean;
  /** The timeline pointer tool (0045): V selects and moves, C (razor) splits where a clip is clicked. */
  tool: "select" | "razor";

  /* Panels */
  railTool: RailTool;
  /** The Audio mixer has taken over the right column (group 19). */
  mixerOpen: boolean;
  /**
   * What the viewer shows for one clip's filters instead of its stored ones, never saved (17A): a filter
   * picked in Effects before Apply (with `label`, "Preview · Blur"), or a radius while its slider is dragged.
   */
  /** `dragged`: the effect whose radius slider is being dragged; the viewer shows that radius even where it is keyed. */
  effectPreview: { clipId: Id; effects: Effect[]; label?: string; dragged?: Id } | null;
  /** A motion preset being tried (17E): the Scale keys it would make on its clip. Nothing is saved. */
  motionPreview: { clipId: Id; label: string; keys: Keyframe[] } | null;
  /** The cut a transition is being picked for, from its + on the timeline (17C). Clears the clip selection. */
  selectedCut: { from: Id; to: Id } | null;
  /** The transition shown in Properties and highlighted on the timeline (17D). Clears the clip selection. */
  selectedTransitionId: Id | null;
  /** A transition the viewer shows before Apply, or while its edge is dragged (17C/I); never saved. */
  transitionPreview: Transition | null;
  /** The keyframe Properties and the timeline lanes show as selected (17F–H); `at` is frames from the clip's start. */
  selectedKey: { clipId: Id; target: KeyTarget; at: Frames } | null;
  /** Tracks whose keyframe lanes are open (17G). */
  keyLanes: Id[];

  /* Agent */
  /** The models of connected providers, and which providers are installed. */
  connection: AgentConnection | null;
  /** Connected in Settings, and whether its last turn found it signed out (a turn that completes clears it). */
  agentProviders: AgentProviders;
  /** Whether each provider's own model list has come. */
  modelLists: Partial<Record<AgentProviderId, "loading" | "ready" | "failed">>;
  chats: Chat[];
  activeChatId: Id | null;
  modelId: string | null;
  effort: string | null;
  /**
   * "Pick on timeline" in progress for a chat. While set, clicking a clip or
   * dragging the ruler creates a reference instead of selecting or seeking.
   */
  picking: { chatId: Id } | null;
  /**
   * How the last pick ended, so the composer can say so. "duplicate" means the
   * target was already attached and nothing was added. `n` increases per pick.
   */
  lastPick: { n: number; chatId: Id; outcome: "added" | "duplicate" | "cancelled"; target?: ContextReference["target"] } | null;
}

export interface EditorActions {
  setTheme(theme: Theme): void;
  setPalette(palette: Palette): void;
  openSettings(page?: SettingsPage): void;
  /** Settings > Providers: use a provider in Tomada, or stop (Tomada only; the CLI stays signed in). */
  setProviderConnected(provider: AgentProviderId, connected: boolean): void;
  /** What was heard last of the chat's two programs on this computer, project or not. */
  programs: Partial<Record<AgentProviderId, ChatProgram>>;
  /** Asks this computer for one of them, and hears that it was installed or signed in since. Null when it can't be asked. */
  lookAt(provider: AgentProviderId): Promise<ChatProgram | null>;
  /** The chat was set up with this provider: it is used from here on, by the open film's chat too. */
  chatIsReady(provider: AgentProviderId, again?: boolean): void;
  /**
   * Show another version of the open film (domain/versions.ts), once what was begun in this one is saved. `auto`: not by
   * the person's own hand, so what they are doing goes first. False when it didn't open.
   */
  openVersion(name: string, auto?: boolean): Promise<boolean>;
  /** Make a version that begins as this one is, and open it. Null, or why not. */
  newVersion(title: string): Promise<string | null>;
  renameVersion(name: string, title: string): Promise<string | null>;
  /** Make the main version like the open one, as one step that Undo takes back, and show it. */
  useAsMain(): Promise<boolean>;
  /**
   * Go into a scene of the film (domain/scenes.ts), or with null back to the film, to the same picture. The film is as it
   * was left: its zoom and what was selected.
   */
  openScene(scene: Id | null, clipId?: Id): Promise<boolean>;
  /** The clip the open scene was entered by: a film can show the same scene in several places. */
  sceneClip: Id | null;
  /** Make a scene of the selected clips, or of the selected group: it takes their place, and the film stays as it looks and sounds. */
  makeScene(): Promise<boolean>;
  /** What is in a scene goes back into the film in its place, as a group with its name. */
  takeSceneApart(clipId: Id): Promise<boolean>;
  /** Bring the films of these projects in as scenes, in this order, behind the one under the playhead or at the next cut: one step. An empty film takes the size and rates of the first. Says why it couldn't, or null. */
  importScenes(from: ScenesFrom): Promise<string | null>;
  /** Files of projects on their way in are being copied into the film's folder, `film`. */
  footage: { film: Id; percent: number; files: readonly string[] } | null;
  /** Stops the copying; resolves once its copies are gone. `closing`: Tomada ends, and the next start says so. */
  cancelFootage(closing?: boolean): Promise<void>;
  /** In a scene, what the film plays there is heard in place of the scene's own sound. Kept for the film on this computer. */
  hearFilm: boolean;
  setHearFilm(on: boolean): void;
  /** Effects came in that wait for the person's word: the viewer asks at once, as long as the playhead stays there. */
  effectsAsk: { projectId: Id; frame: Frames } | null;
  /** The dialog that chooses a project to bring in is open. */
  sceneImport: boolean;
  /** Let the film play the sound of a scene that it only shows. */
  addSceneSound(clipId: Id): Promise<boolean>;
  /** An empty scene behind the one under the playhead, or at the next cut, and into it. */
  newScene(): Promise<boolean>;
  /** Make a scene's place in the film as long as the scene: what comes after moves along. */
  fitScene(clipId: Id): Promise<boolean>;
  /** Name a scene, from the film or from inside it. Says why it couldn't, or null. */
  renameScene(id: Id, name: string): Promise<string | null>;
  /** The name of the scene that is open is being typed. */
  namingScene: boolean;
  /** Start the stopped engine again and reopen the project shown at its head (or refresh Home). */
  restartEngine(): Promise<void>;
  closeSettings(): void;
  openShortcuts(): void;
  closeShortcuts(): void;
  loadHome(): Promise<void>;
  /** Have a card of Home that is `wanted` looked into. `signal` ends when it can't be seen any more. */
  lookAtRecent(recent: RecentProject, signal: AbortSignal): Promise<void>;
  goHome(intent?: "open" | { path: string }): void;
  /** File > Open project: asks for the file, and leaves the project shown only once one is chosen. */
  chooseProject(): Promise<void>;
  openProject(id: Id): Promise<void>;
  /** The open project again from the start, as when it is opened. On Home, with the reason, if it can't be. */
  reopen(): Promise<void>;
  createProject(name: string, folder: string, settings?: NewProject["settings"]): Promise<void>;
  /** Project settings (group 23) as one undoable step. Throws the plain-language reason, for the dialog to show. */
  saveSettings(patch: SettingsPatch): Promise<void>;
  createFromFiles(files: File[]): Promise<void>;
  /**
   * Desktop app: footage dropped on Home, by path. Creates a project named
   * after the first file in the default folder, imports the files, then places
   * them on the timeline one after another, in the order given.
   */
  createFromPaths(paths: string[]): Promise<void>;
  removeRecent(id: Id): Promise<void>;
  undoRemoveRecent(recent: RecentProject): Promise<void>;
  importFiles(files: File[]): Promise<ImportResult | null>;
  /** Desktop app: native Import dialog. Null when cancelled or there's no dialog. */
  pickAndImport(): Promise<ImportResult | null>;
  /** Whether Import opens the native file dialog (desktop app) instead of a file input. */
  nativeImport(): boolean;

  /** Desktop app: import files dropped from the OS, by path. Null when no project is open. */
  importDroppedPaths(paths: string[]): Promise<ImportResult | null>;
  /** What can be done about a media file Tomada can't use: copy it into the workspace, or locate it. Null: nothing here. */
  mediaFix(asset: MediaAsset): "allow" | "copy" | "locate" | null;
  /** Do mediaFix's step and relink the media. Says what happened in the action status; true when relinked. */
  fixMedia(assetId: Id): Promise<boolean>;
  /** Answer "Allow these files?" for media outside the project's folder. False, with the reason said, when it failed. */
  answerOutsideMedia(assetIds: Id[], allow: boolean): Promise<boolean>;
  /** See whether media whose disk was slow to answer has been found. */
  lookAgain(): Promise<void>;

  /*
   * Edits, undo, redo and placements run one at a time in the order asked,
   * each from the state the one before left, so the engine never sees a
   * stale revision.
   */
  /**
   * Resolves true when the edit was applied. `label` is the past-tense status
   * ("Deleted beach.mov"); `undoLabel` is the imperative name the engine keeps
   * for Undo ("Delete beach.mov"), shown as "Undo Delete beach.mov".
   */
  /** `project`: the one it was made in. When that isn't open any more, nothing is changed. */
  edit(op: EditOp, label: string, undoLabel?: string, project?: Id): Promise<boolean>;
  /** The same for a field that says itself why it wasn't taken, and keeps what was typed: null once it is saved. `project`: the one it was typed in; it is saved into no other. */
  tryEdit(op: EditOp, label: string, undoLabel?: string, project?: Id): Promise<string | null>;
  /** Keeps a field's typed text in mind until `release`: settle() saves it by `commit`. `left`: the text that is still there, or null. `drop` lets go of it. */
  holdDraft(commit: () => Promise<void>, left: () => string | null, drop?: () => void): () => void;
  /** Keeps a form in mind that saves nothing by itself: `says` what a restart would lose of it, or null. */
  holdForm(says: () => string | null): () => void;
  /** Saves what is typed and waits for every edit under way: the app is closing. Says what can't be saved as it is, or null. */
  settle(): Promise<string | null>;
  /** What closing Tomada now would cut off, in a sentence; null when nothing. */
  busyWith(): string | null;
  /** What nobody could bring back after closing Tomada, in a sentence; null when nothing. */
  unsent(): string | null;
  /** Whether any project opened this session has a chat: they end with Tomada. */
  chatted(): boolean;
  /** Edits still on their way to the project file. */
  editsWaiting(): number;
  /** What puts these text and graphics layers back as they looked before the first change by hand since the project was opened; null when nothing does. */
  layersBack(layers: readonly Layer[]): Record<Id, LayerPatch> | null;
  /**
   * Engine mode: if another client (an agent) changed the open project, show its
   * latest version and say so. Resolves true when it reloaded. See app/externalChanges.ts.
   */
  syncExternal(): Promise<boolean>;
  /**
   * Add media to the timeline as one undoable edit and select it (the picture
   * clip and its linked sound). The single entry point for Add from Source and
   * double-click / Enter in Media, so the placement rule lives in one place.
   * Planned when its turn comes. Refusals are shown in the action status with
   * the placement's reason. Resolves true when it was added.
   */
  insertMedia(assetId: Id, at: InsertAt): Promise<boolean>;
  /** insertMedia at the timeline playhead, then show the timeline. */
  insertAtPlayhead(assetId: Id): Promise<boolean>;
  /**
   * Place Media items on the timeline from `start` on `target` (a track id,
   * "new" for a new row, undefined for the default row) as one undoable edit,
   * planned when its turn comes against the sequence as it is then. A refusal
   * is a toast that says why. Resolves to the new clip ids, or null.
   */
  placeAssets(assetIds: Id[], start: Frames, target?: Id | "new"): Promise<Id[] | null>;
  /** Files dropped from the OS on the timeline: import them, then place what was imported like placeAssets. */
  dropFilesOnTimeline(paths: string[], start: Frames, target?: Id | "new"): Promise<Id[] | null>;
  /** Null when the connected client can do this; otherwise why not (shown on the unavailable control). */
  unsupported(cap: Capability): string | null;
  /** The same for one specific edit on the open project, when the client's answer depends on its target. */
  unsupportedEdit(op: EditOp): string | null;
  /** Resolves true when a step was undone. */
  undo(): Promise<boolean>;
  redo(): Promise<boolean>;
  /** Make again what was undone before a later edit ended Redo. `keep`: only what leaves that edit in the film. */
  bringBack(keep?: boolean): Promise<boolean>;
  /** Makes the film as it was right after a step of its history, as one new step. `name` is what the status calls it. */
  goTo(step: number, name: string): Promise<boolean>;
  dismissToast(): void;
  /**
   * Engine mode: render the whole timeline to an MP4 in the workspace's exports
   * folder. Progress, the result and any refusal show in the action status.
   * Resolves the result, or null when it was refused or failed.
   */
  exportVideo(options?: ExportOptions): Promise<ExportResult | null>;
  /** Show or close the Export dialog (20). Closing never stops a running export. */
  openExport(): void;
  closeExport(): void;
  /** Transcribe an audio track on this device and make captions from it (18B/H), replacing any there are. */
  generateCaptions(trackId: Id, language: string): Promise<void>;
  /** Stop a running transcription; the captions there were stay. */
  cancelCaptions(): void;
  /** Put a no-speech or failed attempt away, back to setup. */
  dismissCaptionJob(): void;
  selectCue(id: Id | null): void;
  selectLayers(ids: Id[], bar?: string): void;
  selectPart(path: string | null): void;
  openPart(path: string | null): void;
  toggleLayerGroup(key: string): void;
  /** The timeline scrolls to what is selected: for a selection made elsewhere, in the viewer. */
  revealSelection(): void;
  /** Stop the running export, where the client can: nothing is saved. */
  cancelExport(): void;
  /** Make an Editable project copy (20) in a folder of this name. One at a time. */
  copyProject(folderName: string): Promise<void>;
  /** Stop the copy; nothing is left of it. */
  cancelProjectCopy(): void;
  /** Forget a finished or refused copy; a running one stays. */
  clearProjectCopy(): void;
  /** A plain notice that is not an edit (e.g. why a drop or move was refused). */
  /** `keep`: it stays until it is dismissed. */
  notify(text: string, keep?: boolean): void;

  selectClips(ids: Id[], additive?: boolean): void;
  selectAsset(id: Id | null): void;

  seek(frame: Frames): void;
  step(frames: number): void;
  setPlaying(playing: boolean): void;
  togglePlay(): void;
  previewSource(assetId: Id): void;
  setSource(patch: Partial<SourcePreview>): void;
  backToTimeline(): void;
  setExpanded(expanded: boolean): void;

  setZoom(zoom: number): void;
  setRowScale(scale: number): void;
  toggleSnapping(): void;
  setTool(tool: EditorState["tool"]): void;

  setRailTool(tool: RailTool): void;
  setEffectPreview(preview: EditorState["effectPreview"]): void;
  setMotionPreview(preview: EditorState["motionPreview"]): void;
  selectCut(cut: EditorState["selectedCut"]): void;
  selectTransition(id: Id | null): void;
  setTransitionPreview(preview: Transition | null): void;
  selectKey(key: EditorState["selectedKey"]): void;
  toggleKeyLanes(trackId: Id): void;
  setMixerOpen(open: boolean): void;
  /** Shim over the layout store: focusPanel(tab). */
  setDockTab(tab: DockTab): void;

  newChat(): void;
  switchChat(id: Id): void;
  renameChat(id: Id, title: string): void;
  setDraft(text: string): void;
  addReference(ref: ContextReference): void;
  removeReference(refId: Id): void;
  setModel(id: string): void;
  /** Ask again for any model list that couldn't be had (the picker opened). */
  loadModels(): void;
  /** Null: whatever the provider runs the model at. */
  setEffort(effort: string | null): void;
  send(): Promise<void>;
  /** Answers the active chat's agent question. */
  answerAgent(approvalId: string, reply: Reply): void;
  /** Codex's own sandbox on Windows, once looked for: without it Codex asks before every command. */
  codexSandbox: { state: "none" | "needed" | "settingUp" | "ready" | "failed"; error?: string } | null;
  lookAtSandbox(): Promise<void>;
  setUpSandbox(): Promise<void>;
  /** Answers a question with choices that the active chat's agent asked. */
  answerQuestions(approvalId: string, answers: Answers): void;
  /** Ends one thing the active chat's agent left running. */
  endForAgent(taskId: string): void;
  /** Stops the active chat's agent turn. */
  stopAgent(): void;
  startPick(): void;
  /** Esc: leaves selection, transport and the draft untouched. */
  cancelPick(): void;
  /** Adds the picked target to the chat that started picking, then ends picking. */
  completePick(target: ContextReference["target"]): void;
}

export type EditorStore = EditorState & EditorActions;

/** An Editable project copy (20), of the project it was started on. */
export type ProjectCopy = { projectId: Id; folder: string } & (
  | { status: "running"; progress: ExportProgress | null }
  | { status: "done"; result: ProjectCopyResult }
  | { status: "failed"; error: string; originals?: LackingOriginal[] }
);

/** Copy failures whose generic sentence would describe a file or a change instead. */
const COPY_FAILED: Record<string, string> = {
  timeout: "It took too long and was stopped. Nothing was saved.",
  engine_exited: "It stopped before it finished. Nothing was saved. Try again.",
};

/** Export failures whose generic sentence would describe a frame or an edit instead. */
const EXPORT_FAILED: Record<string, string> = {
  render: "Couldn’t export. Tomada couldn’t render part of the video.",
  timeout: "The export is taking too long. It may still finish, so check the exports folder before exporting again.",
  cancelled: "Export cancelled. Nothing was saved.",
};
/** In an engine of its own, a timeout stops that engine: nothing will finish later. */
/** Said of an export asked for as fast that the graphics card didn't make. */
export const NOT_FAST = "Your graphics card couldn’t make it, so it was exported the usual way.";

const EXPORT_FAILED_APART: Record<string, string> = {
  ...EXPORT_FAILED,
  timeout: "The export took too long and was stopped. Nothing was saved.",
  // Its own engine ended, not the app's: editing goes on, and exporting again starts a new one.
  engine_exited: "The export stopped before it finished. Nothing was saved. Export again to try once more.",
};

let ids = 0;
const uid = (p: string) => `${p}-${(ids++).toString(36)}-${Date.now().toString(36)}`;

function blankChat(n: number): Chat {
  return { id: uid("chat"), title: n === 1 ? "New chat" : `New chat ${n}`, createdAt: Date.now(), messages: [], draft: "", draftReferences: [] };
}

/** "4.2 s", "1 min 3 s". */
const formatSeconds = (sec: number) => {
  if (sec < 60) return `${Math.round(sec * 10) / 10} s`;
  const m = Math.floor(sec / 60);
  return `${m} min ${Math.round(sec - m * 60)} s`;
};

/**
 * A rate change the engine refuses names the clip by its id (0.24 set_timeline_rates): say it by what the user sees.
 * Null for any other refusal.
 */
export function settingsRefusal(p: Project, message: string): string | null {
  const m = /clip "([^"]+)" is [^ ]+ s long and would hold no (frame|sample)/.exec(message);
  if (!m) return null;
  const clip = p.sequence.clips.find((c) => c.id === m[1]);
  const asset = clip && assetOf(p.media, clip);
  const ref = clip && p.sequence.tracks.find((t) => t.id === clip.trackId)?.ref;
  const who = asset ? `${asset.name}${ref ? ` on ${ref}` : ""}` : "A clip";
  return `${who} is too short to hold a ${m[2] === "frame" ? "frame" : "sound sample"} at that rate. Lengthen or remove it first.`;
}

/** "C:/work/Trip.toma" -> "Trip". */
const fileStem = (path: string) => path.split(/[\\/]/).pop()!.replace(/\.toma$/i, "");

export function createEditorStore(client: TomadaClient, initial: Partial<EditorState> = {}): StoreApi<EditorStore> {
  const store = createStore<EditorStore>()((put, get) => {
    /**
     * Home shows only an export's or copy's status, so there an editor status that lands late (an edit that was still
     * in flight, a refusal) doesn't replace one: its Cancel, or an outcome nobody has read, would go with it.
     */
    const set = (change: Partial<EditorStore> | ((s: EditorStore) => Partial<EditorStore>)) =>
      put((s) => {
        const next = typeof change === "function" ? change(s) : change;
        const isWork = (t: Toast) => t.startedAt !== undefined || !!t.outcome;
        return (next.screen ?? s.screen) === "home" && next.toast && !isWork(next.toast) && s.toast && isWork(s.toast) ? { ...next, toast: s.toast } : next;
      });
    let toastId = 0;
    /**
     * Bumped whenever a project is entered. Async results started under an
     * older session (another project, or the same one reopened) are dropped so
     * they can't land in whatever is open when they finish.
     */
    let session = 0;
    /** Text and graphics as they were before a hand changed them, and how solid each was before all of it was faded out. */
    const hand = new HandChanges();
    const solid = new Map<Id, number>();
    let waiting = 0;
    let choosing = false;
    const drafts = new Set<{ commit: () => Promise<void>; left: () => string | null; drop?: (() => void) | undefined }>();
    const forms = new Set<() => string | null>();
    /** Files being copied in, or being chosen. */
    let adding = 0;
    const whileAdding = <T>(run: Promise<T>): Promise<T> => {
      const count = (n: number) => {
        adding += n;
        // For who shows busyWith.
        set({});
      };
      count(1);
      return run.finally(() => count(-1));
    };
    const everyChat = () => [...get().chats, ...[...rooms.values()].flatMap((r) => r.chats)];
    /** Stops the export running now, when the client can cancel one. */
    let exportAbort: AbortController | null = null;
    let captionAbort: AbortController | null = null;
    /** The running export's status, put back when a status that replaced it is dismissed. */
    let exportToast: Toast | null = null;
    let copyAbort: AbortController | null = null;
    /** The running copy's status, with its Cancel: it follows the user to Home and to other projects. */
    let copyToast: Toast | null = null;
    /** Aborted with "closing" or "elsewhere" when it wasn't Cancel. */
    let footageAbort: AbortController | null = null;
    let footageJob = Promise.resolve();
    const cutShort = saved(COPYING_KEY);
    if (cutShort) save(COPYING_KEY, "");
    /** The same of files being copied for projects that come in. */
    let footageToast: Toast | null = null;
    /** The status of what runs in the background, a video export, a project copy or files for a scene (one at a time), or null. */
    const workToast = () => (get().exporting ? exportToast : get().projectCopy?.status === "running" ? copyToast : get().footage ? footageToast : null);
    /** What a film is called where it isn't the one on screen: with its version, unless that is main. */
    const filmName = (p: Project) => {
      const name = versionOf(p.id);
      return name === MAIN ? p.name : `${p.name}, “${titleOf(name, get().versions.find((v) => v.name === name)?.title)}”`;
    };
    /** The project on screen, or null on Home. */
    const shownId = () => (get().screen === "editor" ? (get().project?.id ?? null) : null);
    /** Whether the film `id` is on screen, or a scene of it. */
    const onFilm = (id: Id) => filmOf(shownId() ?? "") === id;
    /** A status as it reads at project `at` (null: Home). */
    const readAt = (t: Toast | null, at: Id | null): Toast | null => (t?.elsewhere && (at === null || !t.from || filmOf(t.from) !== filmOf(at)) ? { ...t, text: t.elsewhere } : t);
    /** What goes along to project `at`, or Home: work that's running, or how it ended when that hasn't gone yet. */
    const carried = (at: Id | null) => readAt(workToast() ?? (get().toast?.outcome ? get().toast : null), at);
    /** Says how an export or copy of `from` ended, wherever the user is now. */
    const sayOutcome = (outcome: "ok" | "failed", from: Id, text: string, elsewhere: string, more: Pick<Toast, "detail" | "detailLabel"> = {}) =>
      set({ toast: readAt({ id: ++toastId, text, undoable: false, keep: true, outcome, from, elsewhere, ...more }, shownId()) });
    const sameSession = (s: number, projectId: Id) => s === session && get().project?.id === projectId;
    /** Add imported media to the project, if it's still the one open (even if reopened meanwhile). */
    const mergeImport = (projectId: Id, result: ImportResult): ImportResult => {
      set((s) => {
        if (s.project?.id !== projectId) return {};
        return { project: { ...s.project, media: withMedia(s.project.media, result.imported) }, lastImport: result };
      });
      return result;
    };
    /** Replace the sequence and reconcile everything that points into it. */
    const applyResult = (r: EditResult, extra: Partial<EditorState> = {}) =>
      set((s) => {
        const live = new Set(r.sequence.clips.map((c) => c.id));
        const end = sequenceDuration(r.sequence);
        const before = s.project?.sequence;
        // A new frame rate keeps the playhead at the same time.
        const frame = before && before.fps !== r.sequence.fps ? Math.round((s.frame * r.sequence.fps) / before.fps) : s.frame;
        // The display name follows the title (0.24 set_project_name); cleared, the file's name shows again.
        const name = s.project && before?.title !== r.sequence.title ? (r.sequence.title ?? fileStem(s.project.path)) : s.project?.name;
        const layers = follow(before?.layers ?? [], r.sequence.layers ?? [], r.sequence.fps, s.selectedLayerIds, s.openLayerGroups, s.selectedLayerBar);
        const cut = s.selectedCut && cutOf(r.sequence, s.selectedCut.from, s.selectedCut.to);
        return {
          project: s.project ? { ...s.project, sequence: r.sequence, name: name!, ...(r.media ? { media: r.media } : {}) } : s.project,
          selectedClipIds: s.selectedClipIds.filter((id) => live.has(id)),
          selectedLayerIds: layers.selected,
          selectedLayerBar: layers.key,
          openLayerGroups: layers.open,
          // Its name is all it is known by: one that has gone, or has another now, isn't the one that was selected.
          selectedPart: partNamed(r.sequence, s.selectedPart)?.path ?? null,
          openedPart: partNamed(r.sequence, s.openedPart)?.path ?? null,
          // A cut or transition an edit (or undo) took away is no longer selected.
          ...(s.selectedCut && !cut ? { selectedCut: null } : {}),
          ...(s.selectedTransitionId && !transitionsOf(r.sequence).some((t) => t.id === s.selectedTransitionId) ? { selectedTransitionId: null } : {}),
          frame: Math.min(frame, end),
          canUndo: r.canUndo,
          canRedo: r.canRedo,
          undoLabel: r.undoLabel ?? null,
          // A preview was built on the clip as it was: any edit (undo, the agent's) makes it stale.
          effectPreview: null,
          motionPreview: null,
          ...extra,
        };
      });
    const duration = () => {
      const p = get().project;
      return p ? sequenceDuration(p.sequence) : 0;
    };
    const named = <K extends string>(key: K, scene: SceneName | undefined) => (scene ? ({ [key]: scene } as Record<K, SceneName>) : {});
    /** With the scene it is in, and the one it shows: the ids and times of one scene say nothing in another. */
    const inScene = (ref: ContextReference): ContextReference => {
      const p = get().project;
      return p ? { ...ref, ...named("scene", sceneName(p)), ...(ref.target.kind === "clip" ? named("shows", sceneName(p, ref.target.clipId)) : {}) } : ref;
    };
    const alike = (a: ContextReference, b: ContextReference) => a.scene?.id === b.scene?.id && JSON.stringify(a.target) === JSON.stringify(b.target);
    const updateChat = (fn: (c: Chat) => Chat) =>
      set((s) => ({ chats: s.chats.map((c) => (c.id === s.activeChatId ? fn(c) : c)) }));

    /** How many films have taken the place of the one that was first in this project's file: the film on screen is of `films`. */
    const filmsAt = (projectId: Id) => client.filmsAt?.(projectId) ?? 0;
    let films = 0;
    /**
     * Another film is in the file of the one on screen: it is entered like one that is opened, at the same place in time.
     * So nothing that was begun in the last one ends in it: an edit on its way, a drag, a typed value.
     */
    let filmSaid: { toast: number; unsaved: string[]; typed: string[]; /** The version that was open, which the film lacks. */ lost?: string } | null = null;
    /**
     * Says that another film is there now. A narrow window has room for about ninety characters: what was lost comes first,
     * and Details have the rest. `more`: something else that wasn't saved. False where that is no longer what the status says.
     */
    const sayFilm = (more?: string): boolean => {
      const f = filmSaid;
      if (!f || (more && get().toast?.id !== f.toast)) return false;
      if (more && !f.unsaved.includes(more)) f.unsaved.push(more);
      const what = f.unsaved.length > 1 ? `${f.unsaved.slice(0, -1).join(", ")} and ${f.unsaved.at(-1)}` : f.unsaved[0];
      const text = what
        ? `${what[0]!.toUpperCase()}${what.slice(1)} ${f.unsaved.length > 1 ? "weren’t" : "wasn’t"} saved: this is another film now${f.lost === undefined ? "" : ", on its main version"}.`
        : f.lost === undefined
          ? "This is another film now: it was put in the last one’s place."
          : `This is another film now, on its main version. It has no “${f.lost}”.`;
      const detail = [
        "Another film was put in the last one’s place.",
        ...(f.lost === undefined ? [] : [`It has no version “${f.lost}”, so you see its main one.`]),
        ...(f.typed.length ? [`You were typing: ${f.typed.join("\n")}`] : []),
      ].join("\n");
      set({ toast: { id: f.toast, text, undoable: false, keep: true, ...(what || f.lost !== undefined ? { detail, detailLabel: "What happened:" } : {}) } });
      return true;
    };
    const anotherFilm = async (projectId: Id, fresh: Project, lost: boolean): Promise<boolean> => {
      await handsOff();
      // Left for Home, or for another project that is being opened: what is shown next is read anew.
      if (shownId() !== projectId || get().busy) return false;
      // One right after the other: what the last one cost is still being said.
      const before = filmSaid && get().toast?.id === filmSaid.toast ? filmSaid : null;
      const typed = [...drafts].map((d) => d.left()).filter((t) => t !== null);
      const settings = [...forms].some((says) => says());
      for (const d of [...drafts]) d.drop?.();
      const title = titleOf(versionOf(projectId), get().versions.find((v) => v.name === versionOf(projectId))?.title);
      await enterProject(fresh, null, false, true);
      if (get().project !== fresh) return false;
      const unsaved = [...(before?.unsaved ?? []), ...(typed.length ? ["what you were typing"] : []), ...(settings ? ["what you typed in Settings"] : [])];
      filmSaid = { toast: ++toastId, unsaved: [...new Set(unsaved)], typed: [...(before?.typed ?? []), ...typed], ...(lost ? { lost: title } : {}) };
      sayFilm();
      return true;
    };
    /**
     * Show the project as the engine has it now: sequence, media and history.
     * Selection, playhead and panels stay (applyResult keeps what still exists).
     * False when another project was opened meanwhile.
     */
    const reload = async (projectId: Id): Promise<boolean> => {
      // historyState reads what openProject just fetched, so it must come after it.
      let lost = false;
      let gone = false;
      const fresh = await client.openProject(projectId).catch((e: { code?: string }) => {
        if (sceneOf(projectId) !== null && e.code === "not_found") {
          gone = true;
          return client.openProject(filmOf(projectId));
        }
        if (versionOf(projectId) === MAIN || e.code !== "not_found") throw e;
        lost = true;
        return client.openProject(fileOf(projectId));
      });
      if (gone) {
        await handsOff();
        if (shownId() !== projectId || get().busy) return false;
        await enterProject(fresh);
        get().notify("The scene you were in isn’t in the film any more.");
        return false;
      }
      if (lost || filmsAt(fresh.id) !== films) return anotherFilm(projectId, fresh, lost);
      const history = await client.historyState(projectId);
      if (get().project?.id !== projectId) return false;
      set((s) => (s.project ? { project: { ...s.project, media: fresh.media, ...(fresh.film ? { film: fresh.film } : {}) }, landed: { from: s.project.sequence, to: fresh.sequence, steps: client.broughtBy?.(projectId) } } : {}));
      applyResult({ sequence: fresh.sequence, ...history }, {});
      return true;
    };

    /**
     * An edit or history step the client refused. A stale revision means the
     * project changed elsewhere (another client, an agent): show the latest
     * version rather than guess. Anything else is said in plain words
     * (adapter/engine/errors.ts), with the engine's own text under Details.
     */
    const failed = async (projectId: Id, e: unknown, tell?: (why: string) => void) => {
      const err = e as { code?: string; message?: string };
      console.warn("Tomada: the edit was refused", err.code ?? "", err.message ?? e);
      if (err.code === "stale_revision") {
        const mine = session;
        try {
          await reload(projectId);
        } catch {
          /* keep what is shown; the message below still applies */
        }
        const why = "This project changed elsewhere. Showing the latest version; your change wasn’t applied.";
        if (tell) tell(why);
        // Another film is there now, which the status says already.
        else if (mine === session || (!sayFilm("your last change") && !get().toast?.keep)) set({ toast: { id: ++toastId, text: why, undoable: false } });
        return;
      }
      const plain = plainError(e);
      if (tell) return tell(plain.text);
      set({ toast: { id: ++toastId, text: plain.text, undoable: false, ...(plain.detail ? { detail: plain.detail } : {}) } });
    };

    const runEdit = async (asked: EditOp, label: string, undoLabel?: string, tell?: (why: string) => void, of?: Id, begun = session): Promise<boolean> => {
      const p = get().project;
      if (!p || (of !== undefined && of !== p.id)) {
        if (p && of !== undefined && fileOf(of) === fileOf(p.id)) {
          const why = "You opened another version first, so that change wasn’t made.";
          if (tell) tell(why);
          else set({ toast: { id: ++toastId, text: why, undoable: false } });
        } else tell?.("Its project was closed first.");
        return false;
      }
      if (begun !== session || filmsAt(p.id) !== films) {
        const why = "The film was opened anew first, so that change wasn’t made.";
        if (tell) tell(why);
        else if (!sayFilm("your last change") && !get().toast?.keep) set({ toast: { id: ++toastId, text: why, undoable: false } });
        return false;
      }
      // Picking is never an edit; ignore stray edit requests until it ends.
      if (get().picking) {
        tell?.("Finish or cancel picking for the chat, then save it again.");
        return false;
      }
      let op = asked;
      if (op.type === "layers" && op.act.do === "opacity") {
        const at = new Set(op.ids);
        const mine = (p.sequence.layers ?? []).filter((l) => at.has(l.id));
        if (mine.some((l) => l.opacity > 0)) for (const l of mine) solid.set(l.id, l.opacity);
        else if (mine.some((l) => solid.has(l.id))) op = { ...op, act: { ...op.act, balance: Object.fromEntries(mine.map((l) => [l.id, solid.get(l.id) ?? 0])) } };
      }
      // Never pretend: an edit this client can't do is refused with its reason.
      const why = (op.type === "batch" ? op.ops : [op]).map((o) => client.unsupported(o.type)).find((r) => r !== null) ?? get().unsupportedEdit(op);
      if (why) {
        if (tell) tell(why);
        else set({ toast: { id: ++toastId, text: why, undoable: false } });
        return false;
      }
      const mine = session;
      let r: EditResult;
      try {
        r = await client.applyEdit(p.id, op, undoLabel).catch(async (e: { code?: string; headRevision?: number }) => {
          // What a hand does to text and graphics is worked out from how they are: with an agent's change in, once more.
          // Without a head it is another film that is there now: this was not meant for it.
          if (op.type !== "layers" || e.code !== "stale_revision" || e.headRevision === undefined || !(await reload(p.id)) || mine !== session) throw e;
          return client.applyEdit(p.id, op, undoLabel);
        });
      } catch (e) {
        if (sameSession(mine, p.id)) await failed(p.id, e, tell);
        else tell?.("Its project was closed first.");
        return false;
      }
      if (!sameSession(mine, p.id)) return false;
      if (op.type === "layers") hand.note(get().project?.sequence.layers ?? [], r.sequence.layers ?? [], op.ids);
      if (r.changed === false) {
        if (tell) return false;
        set({ toast: { id: ++toastId, text: "Nothing to change there", undoable: false } });
        return false;
      }
      // An edit that moves, trims, splits or removes a clip away from its neighbour takes the transition
      // on that cut with it, in the same commit (contract); say so after the edit's own words.
      const removed = (op.type === "batch" ? op.ops : [op]).flatMap((o) => (o.type === "removeTransition" ? [o.id] : []));
      const lost = droppedTransitions(p.sequence, r.sequence, removed);
      const dropped = lost.length === 1 ? "Removed the dissolve on its cut: the clips no longer meet." : `Removed ${lost.length} dissolves: their clips no longer meet.`;
      const note = lost.length ? `${label.endsWith(".") ? "" : "."} ${dropped}` : "";
      applyResult(r, {
        // The engine commits each edit to the project file before answering.
        saveState: client.mode === "demo" ? { kind: "unsaved" } : { kind: "saved", at: Date.now() },
        // A trim that shortened a level change or a fade says so under Details, in the engine's words.
        toast: { id: ++toastId, text: label + note, undoable: !r.local, projectId: p.id, ...(r.endedRedo ? { offer: "bringBack" as const } : {}), ...(r.notes?.length ? { detail: r.notes.join("\n"), detailLabel: "The engine also changed:" } : {}) },
      });
      return true;
    };
    const runInsert = async (assetId: Id, at: InsertAt): Promise<boolean> => {
      const s = get();
      const p = s.project;
      if (!p || s.picking) return false;
      const asset = p.media.find((m) => m.id === assetId);
      if (!asset) return false;
      if (asset.status === "missing" || asset.status === "failed") {
        s.notify(`${asset.name} can’t be added. ${asset.statusDetail ?? (asset.status === "missing" ? "The file is missing." : "It couldn’t be read.")}`);
        return false;
      }
      const sourceIn = at.sourceIn ?? 0;
      const duration = at.duration ?? Math.max(1, asset.duration - sourceIn);
      // The one placement rule (features/timeline/editMath.ts): a free track, new rows as needed,
      // linked sound only when the media has sound. Any new rows and the clips are one undo step.
      const result = insertOps(p.sequence, asset, at.start, sourceIn, duration, at.target);
      if (!result.ok) {
        s.notify(result.reason);
        return false;
      }
      if (!(await runEdit(result.op, `Added ${asset.name} at ${formatCompact(at.start, p.sequence.fps)}`, `Add ${asset.name}`))) return false;
      // Select by the picture's id: a client may store linked sound under its own id (the engine uses `X-sound`).
      const seq = get().project?.sequence;
      const first = result.clipIds[0];
      if (seq && first && seq.clips.some((c) => c.id === first)) get().selectClips(withLinked(seq, [first]));
      return true;
    };
    const runUndo = async (): Promise<boolean> => {
      const p = get().project;
      if (!p || get().picking) return false;
      const mine = session;
      let r: EditResult | null;
      try {
        r = await client.undo(p.id);
      } catch (e) {
        if (sameSession(mine, p.id)) await failed(p.id, e);
        return false;
      }
      if (!sameSession(mine, p.id)) return false;
      if (!r) {
        // Nothing before the opening is taken back: whoever made it, the user hasn't seen it being made.
        const h = await client.historyState(p.id).catch(() => null);
        if (!sameSession(mine, p.id)) return false;
        set({ canUndo: h?.canUndo ?? false, undoLabel: null, toast: { id: ++toastId, text: "That’s how it was when you opened it.", undoable: false } });
        return false;
      }
      const told = tookBack(get().project?.sequence ?? r.sequence, r);
      applyResult(r, { toast: { id: ++toastId, text: told ?? "Undone", undoable: false, ...(told ? { offer: "redo" as const, projectId: p.id } : {}) } });
      return true;
    };
    const runRedo = async (): Promise<boolean> => {
      const p = get().project;
      if (!p || get().picking) return false;
      if (client.unsupported("redo")) return false;
      const mine = session;
      let r: EditResult | null;
      try {
        r = await client.redo(p.id);
      } catch (e) {
        if (sameSession(mine, p.id)) await failed(p.id, e);
        return false;
      }
      if (!sameSession(mine, p.id)) return false;
      if (!r) {
        set({ canRedo: false });
        return false;
      }
      // "Took back …" with its Redo is over, and so is an edit's with its Undo: either would now do another step than it says.
      const { toast } = get();
      applyResult(r, toast?.offer || toast?.undoable ? { toast: null } : {});
      return true;
    };
    const runGoTo = async (step: number, name: string): Promise<boolean> => {
      const p = get().project;
      if (!p || get().picking || !client.goTo) return false;
      const mine = session;
      let r: EditResult | null;
      try {
        r = await client.goTo(p.id, step);
      } catch (e) {
        if (sameSession(mine, p.id)) await failed(p.id, e);
        return false;
      }
      if (!sameSession(mine, p.id)) return false;
      if (!r) set({ toast: { id: ++toastId, text: "The film is like that already.", undoable: false } });
      // One Redo: a status that offers a step of its own is over, as after Redo.
      else if (r.redone) applyResult(r, get().toast?.offer || get().toast?.undoable ? { toast: null } : {});
      else
        applyResult(r, {
          saveState: client.mode === "demo" ? { kind: "unsaved" } : { kind: "saved", at: Date.now() },
          toast: { id: ++toastId, text: `Went back to ${name}`, undoable: true, projectId: p.id },
        });
      return !!r;
    };
    const runBringBack = async (keep?: boolean): Promise<boolean> => {
      const p = get().project;
      if (!p || get().picking || !client.bringBack) return false;
      const mine = session;
      let r: EditResult | null;
      try {
        r = await client.bringBack(p.id, keep);
      } catch (e) {
        if (!sameSession(mine, p.id)) return false;
        const why = plainError(e);
        // An engine that stopped or took too long is another matter than a change in the way.
        if ((e as { code?: string }).code !== "invalid_op") await failed(p.id, e);
        else set({ toast: { id: ++toastId, text: "It doesn’t fit with what you changed since. Undo or delete that first, then bring it back.", undoable: false, detail: why.detail ?? why.text } });
        return false;
      }
      if (!sameSession(mine, p.id)) return false;
      if (!r) set({ toast: { id: ++toastId, text: "There’s nothing undone left to bring back.", undoable: false } });
      else applyResult(r, { toast: { id: ++toastId, text: r.wentBack ? wentBackText(r.wentBack) : `Brought back ${r.brought ?? "what you undid"}`, undoable: true, projectId: p.id } });
      return !!r;
    };
    const runPlace = async (assetIds: Id[], start: Frames, target?: Id | "new"): Promise<Id[] | null> => {
      const p = get().project;
      if (!p || get().picking) return null;
      const assets = assetIds.map((id) => p.media.find((m) => m.id === id)).filter((m) => m !== undefined);
      if (assets.length === 0) {
        get().notify("That media item is no longer in this project.");
        return null;
      }
      const plan = placeAssetsOps(p.sequence, assets, start, target);
      if (!plan.ok) {
        get().notify(plan.reason);
        return null;
      }
      const what = assets.length === 1 ? assets[0]!.name : `${assets.length} clips`;
      const before = p.sequence;
      if (!(await runEdit(plan.op, `Added ${what} at ${formatCompact(start, p.sequence.fps)}`, `Add ${what}`))) return null;
      const after = get().project?.sequence;
      if (!after || after === before || get().project?.id !== p.id) return null;
      // The engine may rename clip ids, so select what is new rather than the planned ids.
      const old = new Set(before.clips.map((c) => c.id));
      const added = after.clips.filter((c) => !old.has(c.id)).map((c) => c.id);
      // One thing just placed is likely changed next. Several would all go with the next Delete.
      get().selectClips(assets.length === 1 ? added : []);
      return added;
    };
    /** The installed providers of the open project's agent host, before Settings' connections filter them. */
    let allAgents: AgentConnection | null = null;
    const catalog: ModelCatalog = {};
    const saveModel = (model: AgentModel, effort: string | null) => save(MODEL_KEY, JSON.stringify({ id: model.id, label: model.label, effort } satisfies ModelChoice));
    const effortFor = (model: AgentModel, wanted: string | null) => (wanted && model.efforts.includes(wanted) ? wanted : (model.defaultEffort ?? null));
    /**
     * Applies the providers' state: saved, and the composer's models follow it. `choose`: nothing is chosen yet, so
     * take the user's saved model, or a default (of the provider just connected, else the first). Otherwise the
     * chosen model stays; one whose provider went leaves none chosen, never a silent switch to another provider.
     */
    const showAgents = (providers: AgentProviders, choose?: AgentProviderId | "any") => {
      save(PROVIDERS_KEY, JSON.stringify({ claude: providers.claude.connected, codex: providers.codex.connected }));
      if (!allAgents) return set({ agentProviders: providers });
      const choice = savedModel();
      const chosen = get().modelId;
      const connection = agentView(allAgents, providers, catalog, choice, get().connection?.models.find((m) => m.id === chosen));
      const { models } = connection;
      const owner = providerOf(chosen);
      // A row from its provider's list says which efforts there are, none included; a placeholder doesn't know.
      const listed = (m: AgentModel) => !allAgents?.installed || !!catalog[providerOf(m.id)!];
      let model = models.find((m) => m.id === chosen);
      let effort = get().effort;
      if (model) {
        if (listed(model)) effort = effortFor(model, effort);
      } else if (chosen) {
        model = models.find((m) => m.isDefault && providerOf(m.id) === owner);
        effort = model ? effortFor(model, null) : null;
        // The provider's default before its list came is the same model, now by name. Any other has gone: say so.
        if (model && chosen !== `${owner}:default`) {
          saveModel(model, effort);
          get().notify(`${choice?.id === chosen ? choice.label : "The chosen model"} is no longer offered by ${model.provider}. Now using its default, ${model.label}.`);
        }
      } else if (choose) {
        const saved = choice && models.find((m) => m.id === choice.id);
        // A saved model whose provider isn't connected waits for it, unless another was just connected instead.
        model = saved ?? (choice && choose === "any" && allAgents.installed ? undefined : models.find((m) => m.isDefault && (choose === "any" || providerOf(m.id) === choose)) ?? (allAgents.installed ? undefined : models[0]));
        effort = saved && !listed(saved) ? choice.effort : model ? effortFor(model, saved ? choice.effort : null) : null;
      }
      set({ agentProviders: providers, connection, modelId: model?.id ?? null, effort: model ? effort : null });
    };
    /** Asks each connected provider for its models, once, in the background: opening a project never waits for it. */
    const loadModels = () => {
      const project = get().project;
      const installed = allAgents?.installed;
      if (!project || !installed || !client.agentModels) return;
      for (const p of ["claude", "codex"] as const) {
        if (!installed[p] || !get().agentProviders[p].connected || catalog[p] || get().modelLists[p] === "loading") continue;
        set((s) => ({ modelLists: { ...s.modelLists, [p]: "loading" } }));
        void client.agentModels(project.id, p).then((list) => {
          if (list?.length) catalog[p] = list;
          set((s) => ({ modelLists: { ...s.modelLists, [p]: list?.length ? "ready" : "failed" } }));
          showAgents(get().agentProviders);
          // Said before the first request, not after it. The list is there: it tells whether a sign-in is needed at all.
          void get().lookAt(p);
          // The project closed on the way, and its agent host with it: ask the new one's.
          if (!list?.length && get().project?.id !== project.id) loadModels();
        });
      }
    };
    /** Hears again who is installed, once `provider` has been since the film was opened. One at a time: it can start the host anew. */
    let asking: Promise<void> | null = null;
    const askAgents = (provider: AgentProviderId): Promise<void> =>
      (asking ??= (async () => {
        const { project } = get();
        const mine = session;
        if (!project) return;
        const all = await client.agentConnection(project.id);
        if (mine !== session) return;
        allAgents = all;
        showAgents(get().agentProviders, provider);
        loadModels();
      })().finally(() => (asking = null)));
    /** The one the chat was just set up with: taken over whichever was used before, once the film's chat has it. */
    let wanted: AgentProviderId | null = null;
    const takeWanted = () => {
      const own = get().connection?.models.find((m) => m.isDefault && providerOf(m.id) === wanted);
      if (!own) return;
      if (providerOf(get().modelId) !== wanted) get().setModel(own.id);
      wanted = null;
    };
    const connect = (provider: AgentProviderId, connected: boolean) => {
      // Connected again: its list may have changed since.
      if (connected) delete catalog[provider];
      showAgents({ ...get().agentProviders, [provider]: { connected, signedOut: false } }, connected ? provider : undefined);
      if (connected) set({ firstStart: false });
      loadModels();
    };
    /** The tail of the edit queue. Each step handles its own failures, so the chain never rejects. */
    let queue: Promise<unknown> = Promise.resolve();
    const serial = <T,>(step: () => Promise<T>): Promise<T> => {
      const run = queue.then(step);
      queue = run.catch(() => {});
      return run;
    };
    /** A step for the version on screen as it is asked for: not made in another one opened before its turn. */
    const here = <T,>(instead: T, step: () => Promise<T>): Promise<T> => {
      const [id, mine] = [get().project?.id, session];
      return serial(async () => (get().project?.id === id && mine === session && (id === undefined || filmsAt(id) === films) ? step() : instead));
    };

    /**
     * The Agent panel of every project opened this session but the one shown, by project: its chats and drafts, the chat
     * open, and the model. In memory only: a project's file never holds its chats.
     */
    type AgentRoom = Pick<EditorState, "chats" | "activeChatId" | "modelId" | "effort">;
    const rooms = new Map<Id, AgentRoom>();
    /** Changes a project's chats, shown or not: a turn goes on in its own project whichever one is open. */
    const inRoom = (projectId: Id, fn: (chats: Chat[]) => Chat[]) => {
      // The chats are the film's, whichever version is open.
      const file = fileOf(projectId);
      const open = get().project;
      if (open && fileOf(open.id) === file) return set((s) => ({ chats: fn(s.chats) }));
      const room = rooms.get(file);
      if (room) rooms.set(file, { ...room, chats: fn(room.chats) });
    };

    /**
     * What an agent says, shown. Text comes in many small pieces: the first shows at once, those that follow together.
     * Whatever else happens shows what is held first, so that nothing is lost or out of order.
     */
    const inPieces = (show: (e: ProviderEvent) => void) => {
      let held: Extract<ProviderEvent, { type: "text.delta" }> | null = null;
      let timer: ReturnType<typeof setTimeout> | undefined;
      const release = () => {
        clearTimeout(timer);
        timer = undefined;
        const e = held;
        held = null;
        if (e) show(e);
      };
      const gather = () => {
        const more = held !== null;
        release();
        if (more) timer = setTimeout(gather, AGENT_TEXT_MS);
      };
      const hear = (e: ProviderEvent): void => {
        if (e.type !== "text.delta") return release(), show(e);
        held = held ? { ...held, text: held.text + e.text } : e;
        if (timer === undefined) gather();
      };
      return { hear, release };
    };
    /** The chat made a version: it opens where the person asked for it and still is; else it is offered. */
    const versionMade = (projectId: Id, name: string, asked: boolean) => {
      const p = get().project;
      const at = p && fileOf(p.id) === fileOf(projectId) ? p : null;
      if (!at) return;
      showVersions(at.id);
      const title = titleOf(name, get().versions.find((v) => v.name === name)?.title);
      const offer = () => set((s) => ({ newsIn: { ...s.newsIn, [name]: "new" }, toast: { id: ++toastId, text: `The chat made a new version, “${title}”.`, undoable: false, keep: true, version: name, projectId: get().project!.id } }));
      // They asked for it here, and are still where they asked. Gone elsewhere since, it waits for them.
      if (!asked || at.id !== projectId || !shownId()) return offer();
      void get().openVersion(name, true).then((opened) => (opened ? set({ toast: { id: ++toastId, text: `This is the new version, “${title}”. The one you had stays as it is.`, undoable: false, keep: true, names: name } }) : offer()));
    };
    /** Outside a request: a turn that a chat's agent begins by itself, and what it left running. By chat, the reply it writes. */
    const ownTurns = new Map<Id, { hear: (e: ProviderEvent) => void }>();
    client.hearAgent?.((chatId, e) => {
      const open = get().project;
      const file = get().chats.some((c) => c.id === chatId) ? open && fileOf(open.id) : [...rooms].find(([, r]) => r.chats.some((c) => c.id === chatId))?.[0];
      if (!file) return;
      const change = (fn: (c: Chat) => Chat) => inRoom(file, (chats) => chats.map((c) => (c.id === chatId ? fn(c) : c)));
      if (e.type === "background") return change((c) => ({ ...c, running: e.tasks }));
      if (e.type === "turn.started") {
        const reply = { ...agentReply(uid("msg"), Date.now()), own: true as const };
        change((c) => ({ ...c, messages: [...c.messages, reply] }));
        const show = (x: ProviderEvent) => (x.type === "version.made" ? versionMade(file, x.name, false) : change((c) => ({ ...c, messages: c.messages.map((m) => (m.id === reply.id ? applyAgentEvent(m, x) : m)) })));
        ownTurns.set(chatId, inPieces(show));
      }
      ownTurns.get(chatId)?.hear(e);
      if (e.type !== "turn.done") return;
      ownTurns.delete(chatId);
      if (e.models && e.status === "completed") client.modelsUsed?.(e.models);
    });

    /** What Undo and Redo can do is known fully only once the history is read: after the project shows, not before. */
    const refreshHistory = () => {
      const p = get().project;
      const mine = session;
      if (!p || !client.readHistory) return;
      void client.readHistory(p.id).then(
        (h) => sameSession(mine, p.id) && set({ canUndo: h.canUndo, canRedo: h.canRedo, undoLabel: h.undoLabel ?? null }),
        () => {},
      );
    };

    let stopNews = () => {};
    /** The film's versions as they are now. A line at the top that names one of them takes its new name. */
    const showVersions = (id: Id) =>
      set((s) => {
        const versions = client.versions?.(id) ?? [];
        const named = s.toast?.names ?? s.toast?.version;
        const [was, now] = [s.versions, versions].map((all) => all.find((v) => v.name === named)?.title);
        return { versions, ...(s.toast && was && now && was !== now ? { toast: { ...s.toast, text: s.toast.text.replace(`\u201c${was}\u201d`, () => `\u201c${now}\u201d`) } } : {}) };
      });
    /** The versions there are, and what happens to them from here on. */
    const followVersions = (id: Id) => {
      stopNews();
      stopNews = client.watchVersions?.(id, (news) => get().project?.id === id && heardOf(news)) ?? (() => {});
      showVersions(id);
    };
    /** Who changed main last while another version was open, and when: said once, not at each of their edits. */
    let told = { name: "", who: "", at: 0 };
    const heardOf = (news: VersionNews) => {
      const p = get().project;
      if (!p) return;
      showVersions(p.id);
      const { version, what } = news;
      const here = versionOf(p.id);
      if (news.own || version.name === here || what === "renamed") return;
      set((s) => ({ newsIn: { ...s.newsIn, [version.name]: s.newsIn[version.name] ?? (what === "made" ? "new" : "changed") } }));
      const who = whoOf(news.author) === "you" ? "Someone" : whoName(news);
      // This app's chat says itself what it made, and opens it.
      if (what === "made" && news.author?.startsWith("tomada-desktop-agent")) return;
      const now = Date.now();
      const again = told.name === version.name && told.who === who && now - told.at < 60_000;
      told = { name: version.name, who, at: now };
      if (what === "changed" && again) return;
      const which = version.name === MAIN ? "the main version" : `\u201c${version.title}\u201d`;
      const text = what === "made" ? `${who} made a new version, ${which}.` : `${who} is changing ${which}, not this one.`;
      set((s) => (s.toast?.startedAt !== undefined || s.toast?.outcome ? {} : { toast: { id: ++toastId, text, undoable: false, keep: true, version: version.name, projectId: p.id } }));
    };

    /** `created`: a new project, which starts with no chats even where an earlier one at its path had some. `inPlace`: another film in the file of the one on screen. */
    /** How the film was when a scene of it was opened. */
    let filmLeft: { id: Id; zoom: number; selectedClipIds: Id[] } | null = null;
    /** Scenes that were empty when they were opened, with their place then: they get the length they need on the way back. */
    const begun = new Map<Id, { clipId: Id; duration: number }>();
    /** One of the changes to scenes, in the film. What it does to the rest is said with it, or why it can't be done. */
    const changeScene = async (op: SceneOp, says: string, undo: string): Promise<boolean> => {
      const p = get().project;
      if (!p) return false;
      let plan;
      try {
        plan = planScene(p.sequence, op, (c) => clipName(p.media, c));
      } catch (e) {
        get().notify(plainError(e).text);
        return false;
      }
      if (plan.problem) {
        get().notify(plan.problem);
        return false;
      }
      return get().edit(op, roomSays(says, plan.across), undo, p.id);
    };

    /** The projects' films as scenes, in one step, where the one at `frame` ends. Says why not, or null. */
    const planImports = (p: Project, from: ScenesFrom, frame: Frames) => {
      const { at } = newSceneAt(p.sequence, frame);
      const own = from[0]!.fit.format;
      const format = own && isEmpty(p.sequence) && formatProblem(own, formatOf(p.sequence), "") ? own : undefined;
      const fps = format ? rateValue(format.rate) : p.sequence.fps;
      const op = { type: "importScenes" as const, at, ...(format ? { format } : {}), scenes: from.map(({ file, name, fit }) => ({ id: uid("scene"), clipId: uid("c"), name: name.slice(0, 60), file, duration: Math.max(1, Math.round(fit.seconds * fps)), sound: fit.sounds > 0, ...(fit.gainDb ? { gainDb: fit.gainDb } : {}) })) };
      return { op, ...placeImports(p.sequence, op, (c) => clipName(p.media, c)) };
    };
    const bringIn = async (from: ScenesFrom, frame: Frames): Promise<string | null> => {
      const p = get().project!;
      const { op, across, problem } = planImports(p, from, frame);
      const [what, as, it] = from.length === 1 ? [from[0]!.name, "a scene", "it"] : [`${from.length} projects`, "scenes", "them"];
      if (problem) return problem;
      const why = await get().tryEdit(op, roomSays(`Brought in ${what} as ${as}.`, across, it), `Bring in ${what}`, p.id);
      if (why !== null) return why;
      const now = get().project;
      const made = new Set(op.scenes.map((s) => s.clipId));
      const clips = now?.sequence.clips.filter((c) => made.has(c.id)) ?? [];
      // Their files came along: Media has them once they are read.
      if (now) set({ project: { ...now, media: (await client.openProject(now.id, { quick: true })).media } });
      if (clips.length) get().selectClips(withLinked(get().project!.sequence, clips.map((c) => c.id))), get().seek(op.at);
      if (now && from.some((f) => f.fit.effects?.length)) set({ effectsAsk: { projectId: now.id, frame: get().frame } });
      void get().lookAgain();
      return null;
    };

    /** Their files first, beside everything else, and then the scenes. */
    const copyFirst = async (p: Project, from: ScenesFrom, frame: Frames, bytes: number) => {
      const abort = new AbortController();
      footageAbort = abort;
      save(COPYING_KEY, p.name);
      const says = (percent: number) => `Copying ${bytesOf((bytes * percent) / 100, bytes)}`;
      const show = (percent: number) => {
        footageToast = { id: footageToast?.id ?? ++toastId, text: says(percent), undoable: false, startedAt: footageToast?.startedAt ?? Date.now(), cancellable: true, from: p.id, elsewhere: `${says(percent)} for ${p.name}` };
        const mine = footageToast;
        // Another status in its place stays there.
        set((s) => ({ footage: { film: p.id, percent, files: from.map((f) => f.file) }, ...(!s.toast || s.toast.id === mine.id || percent === 0 ? { toast: readAt(mine, shownId()) } : {}) }));
      };
      show(0);
      let why: string | null;
      try {
        const left = await client.copyFootage!(p.id, from.map((f) => f.file), { signal: abort.signal, onProgress: ({ percent }) => !abort.signal.aborted && show(percent) });
        const stayed = left.length < 3 ? left.map((l) => `${from.find((f) => f.file === l.file)!.name} stayed out: ${l.why}`).join(" ") : `${left.length} stayed out, because files they play changed or are gone.`;
        // From inside a scene back to the film: that is where they go, and where one sees them.
        if (sceneOf(get().project!.id) !== null) {
          if (onFilm(p.id)) await get().openScene(null);
          else set({ project: await client.openProject(p.id, { quick: true }) });
        }
        const rest = from.filter((f) => !left.some((l) => l.file === f.file));
        why = !rest.length ? stayed : await bringIn(rest, frame);
        if (why === null && stayed) set((s) => (s.toast ? { toast: { ...s.toast, text: `${s.toast.text} ${stayed}`, keep: true } } : {}));
      } catch (e) {
        why = abort.signal.aborted ? "" : plainError(e).text;
      }
      const gone = await client.footageDone?.(p.id, why === null).catch((e: unknown) => console.warn("Tomada: what was copied for the scenes stayed", e));
      if (gone?.length) set((s) => (s.project && filmOf(s.project.id) === p.id ? { project: { ...s.project, media: s.project.media.filter((m) => !gone.includes(m.id)) } } : {}));
      await client.letGoProjects?.(p.id, from.map((f) => f.file)).catch((e: unknown) => console.warn("Tomada: what was allowed for the scenes stayed", e));
      const mine = footageToast;
      [footageAbort, footageToast] = [null, null];
      set((s) => ({ footage: null, ...(s.toast?.id === mine?.id ? { toast: null } : {}) }));
      if (abort.signal.reason === "closing") return;
      save(COPYING_KEY, "");
      if (abort.signal.reason === "elsewhere") sayOutcome("failed", p.id, copyingStopped(p.name), copyingStopped(p.name));
      else if (why !== null) sayOutcome(why ? "failed" : "ok", p.id, why ? `Nothing was brought in. ${why}` : "Stopped. Nothing was brought in.", why ? `Nothing was brought into ${p.name}. ${why}` : `Stopped. Nothing was brought into ${p.name}.`);
    };

    /** A scene that was made and filled gets the length it needs in the film, and its sound beside it: one step. */
    const giveRoom = async (s: PlacedScene) => {
      const p = get().project!;
      const by = beyond(s);
      const fit = by === 0 ? null : ({ type: "fitScene", clipId: s.clip.id } as const);
      if (!unheard(p.sequence, s)) return void (fit && (await get().fitScene(s.clip.id)));
      try {
        const plan = fit && planScene(p.sequence, fit, (c) => clipName(p.media, c));
        if (plan?.problem) return get().notify(plan.problem);
        const film = plan?.film ?? p.sequence;
        const sound = { type: "sceneSound", clipId: s.clip.id, track: soundRowFor(film, film.clips.find((c) => c.id === s.clip.id)!) } as const;
        await get().edit({ type: "batch", ops: [sound, ...(fit ? [fit] : [])] }, roomSays(fitSaid(s, p.sequence.fps), plan?.across ?? []), `Fit scene ${s.n}`, p.id);
      } catch (e) {
        get().notify(plainError(e).text);
      }
    };
    const fitSaid = (s: PlacedScene, fps: number) => `Scene ${s.n} is ${((s.scene.runs - s.clip.sourceIn) / fps).toFixed(1)} s long in the film now.`;

    const enterProject = async (project: Project, lastImport: ImportResult | null = null, created = false, inPlace = false, place: Partial<Pick<EditorState, "frame" | "zoom" | "selectedClipIds">> = {}) => {
      const mine = ++session;
      films = filmsAt(project.id);
      wanted = null;
      // A transcription belongs to the project it was started in.
      captionAbort?.abort();
      captionAbort = null;
      // Files for scenes are for the film one is in: nothing changes one that nobody looks at.
      if (filmOf(project.id) !== (get().footage?.film ?? filmOf(project.id))) footageAbort?.abort("elsewhere");
      // Not waited for: its program takes a second to start, and the project shows without it.
      const agents = client.agentConnection(project.id);
      const history = await client.historyState(project.id);
      if (mine !== session || (inPlace && get().screen !== "editor")) return;
      const left = get();
      const file = fileOf(project.id);
      /** Another version of the film that is on screen: the person stays where they are in it. */
      const beside = left.screen === "editor" && !!left.project && (inPlace || left.project.id !== project.id) && fileOf(left.project.id) === file;
      if (left.project) rooms.set(fileOf(left.project.id), { chats: left.chats, activeChatId: left.activeChatId, modelId: left.modelId, effort: left.effort });
      if (created) {
        for (const c of rooms.get(file)?.chats ?? []) if (agentWorking(c.messages)) client.stopAgent?.(c.id);
        rooms.delete(file);
      }
      const chat = blankChat(1);
      const room: AgentRoom = rooms.get(file) ?? { chats: [chat], activeChatId: chat.id, modelId: null, effort: null };
      // Shown from here on: the store has it.
      rooms.delete(file);
      hand.clear();
      solid.clear();
      set({
        screen: "editor",
        firstStart: false,
        project,
        ...(inPlace ? { replaced: left.replaced + 1 } : {}),
        // The last project's status (and its Undo) goes with it; a running export's or copy's stays, and its outcome.
        toast: carried(project.id),
        captionJob: null,
        selectedCueId: null,
        selectedLayerIds: [],
        openLayerGroups: [],
        selectedPart: null,
        openedPart: null,
        exportOpen: false,
        lastExport: null,
        // A running copy goes on, as a running export does.
        projectCopy: get().projectCopy?.status === "running" ? get().projectCopy : null,
        saveState: client.mode === "demo" ? { kind: "unsaved" } : { kind: "saved", at: project.modifiedAt },
        canUndo: history.canUndo,
        canRedo: history.canRedo,
        undoLabel: history.undoLabel ?? null,
        selectedClipIds: [],
        effectPreview: null,
        // A cut, dissolve or preview from the project before means nothing here (review P2).
        selectedCut: null,
        selectedTransitionId: null,
        transitionPreview: null,
        motionPreview: null,
        selectedKey: null,
        selectedAssetId: null,
        playTarget: "timeline",
        frame: beside ? Math.min(Math.round((left.frame * project.sequence.fps) / left.project!.sequence.fps), sequenceDuration(project.sequence)) : 0,
        playing: false,
        source: null,
        expanded: beside && left.expanded,
        zoom: beside ? left.zoom : 1,
        rowScale: beside ? left.rowScale : savedRows(file),
        newsIn: beside ? Object.fromEntries(Object.entries(left.newsIn).filter(([n]) => n !== versionOf(project.id))) : {},
        landed: null,
        ...room,
        homeError: null,
        picking: null,
        // Set with the screen change so the Media panel sees it on its first render; never carried into another project.
        lastImport,
        namingScene: false,
        sceneImport: false,
        hearFilm: saved(HEAR_KEY + file) === "1",
        effectsAsk: null,
        ...place,
        // Rejections are listed in the Media panel, so make sure it's the one showing.
        ...(lastImport && lastImport.rejected.length > 0 ? { railTool: "media" as const } : {}),
      });
      save(VERSION_KEY + file, versionOf(project.id));
      followVersions(project.id);
      // As the last project had it until this one's says; nothing for the first.
      showAgents(get().agentProviders, "any");
      void agents.then((all) => {
        if (mine !== session) return;
        allAgents = all;
        showAgents(get().agentProviders, "any");
        loadModels();
      });
      if (lastImport && lastImport.rejected.length > 0) useLayout.getState().focusPanel("media");
      refreshHistory();
    };

    return {
      client,
      screen: "home",
      theme: savedTheme(),
      palette: savedPalette(),
      settings: null,
      shortcuts: false,
      homeIntent: null,
      engine: { state: "up" },
      engineEpoch: 0,
      recents: [],
      firstStart: !!client.chatProgram && saved(FIRST_KEY) === null && saved(PROVIDERS_KEY) === null,
      skipFirstStart: () => {
        save(FIRST_KEY, "skipped");
        set({ firstStart: false });
      },
      homeError: null,
      lastImport: null,
      busy: null,
      exporting: false,
      exportJob: null,
      captionJob: null,
      selectedCueId: null,
      selectedLayerIds: [],
      selectedLayerBar: null,
      openLayerGroups: [],
      selectedPart: null,
      openedPart: null,
      replaced: 0,
      reveals: 0,
      versions: [],
      newsIn: {},
      landed: null,
      exportProgress: null,
      exportOpen: false,
      lastExport: null,
      exportStartedAt: null,
      projectCopy: null,
      project: null,
      saveState: { kind: "unsaved" },
      canUndo: false,
      canRedo: false,
      undoLabel: null,
      toast: cutShort ? { id: ++toastId, text: copyingStopped(cutShort), undoable: false, keep: true, outcome: "failed" } : null,
      selectedClipIds: [],
      selectedAssetId: null,
      playTarget: "timeline",
      frame: 0,
      playing: false,
      source: null,
      expanded: false,
      zoom: 1,
      rowScale: 1,
      snapping: true,
      tool: "select",
      railTool: "media",
      mixerOpen: false,
      effectPreview: null,
      motionPreview: null,
      selectedCut: null,
      selectedTransitionId: null,
      transitionPreview: null,
      selectedKey: null,
      keyLanes: [],
      connection: null,
      agentProviders: savedProviders(),
      modelLists: {},
      chats: [],
      activeChatId: null,
      modelId: null,
      effort: null,
      picking: null,
      lastPick: null,
      ...initial,

      setTheme: (theme) => {
        set({ theme });
        save(THEME_KEY, theme);
      },
      setPalette: (palette) => {
        set({ palette });
        save(PALETTE_KEY, palette);
      },
      openSettings: (page = "general") => set({ settings: page }),
      setProviderConnected: (provider, connected) => {
        connect(provider, connected);
        if (connected) void get().lookAt(provider);
        else wanted = null;
      },
      programs: {},
      lookAt: async (provider) => {
        const p = (await client.chatProgram?.(provider).catch(() => null)) ?? null;
        if (!p) return null;
        // One that doesn't say this time takes back nothing it said before.
        const before = get().programs[provider]?.signedIn ?? null;
        const says = p.installed ? (p.signedIn ?? before) : null;
        set((s) => ({ programs: { ...s.programs, [provider]: { ...p, signedIn: says } } }));
        // Its own word on the sign-in, where that is what it runs on. "Yes" takes back only its own "no": one that says
        // yes and was refused stays signed out.
        // Codex says no to people with a key or gateway of their own, which only its list tells.
        const mine = get().agentProviders[provider];
        const own = provider === "codex" ? (catalog.codex ? catalog.codex.some((m) => m.ownKey) : null) : false;
        const signedOut = says === false ? (own === null ? mine.signedOut : !own) : before === false && says ? false : mine.signedOut;
        if (mine.connected && signedOut !== mine.signedOut) set((s) => ({ agentProviders: { ...s.agentProviders, [provider]: { ...mine, signedOut } } }));
        // Installed since the film was opened.
        if (p.installed && mine.connected && allAgents?.installed?.[provider] === false) await askAgents(provider);
        return p;
      },
      chatIsReady: (provider, again = false) => {
        connect(provider, true);
        client.signedInAnew?.(provider);
        // It was in use already: the chat stays with the model, and with the one, that the person has.
        if (again) return;
        const saved = savedModel();
        if (!saved || providerOf(saved.id) !== provider) saveModel(ownDefault(provider), null);
        // The film's chat heard who is installed before this one was.
        wanted = provider;
        if (allAgents?.installed?.[provider] === false) void askAgents(provider).then(takeWanted);
        else takeWanted();
      },
      loadModels,
      closeSettings: () => set({ settings: null }),
      openShortcuts: () => set({ shortcuts: true }),
      closeShortcuts: () => set({ shortcuts: false }),
      restartEngine: async () => {
        const restart = client.restartEngine;
        if (!restart || get().engine.state === "restarting") return;
        set({ engine: { state: "restarting" } });
        try {
          await restart();
        } catch (e) {
          set({ engine: { state: "down", error: (e as Error).message } });
          return;
        }
        set({ engine: { state: "up" } });
        const shown = get().screen === "editor" ? get().project : null;
        if (!shown) return void (await get().loadHome());
        try {
          await enterProject(await client.openProject(shown.id));
        } catch (e) {
          get().notify(`The engine started again, but ${shown.name} didn’t open. ${(e as Error).message}`);
        }
        // Only now: the live-refresh watch set up again on this bump needs the project open in the new engine.
        set((s) => ({ engineEpoch: s.engineEpoch + 1 }));
      },

      loadHome: async () => set({ recents: await client.listRecents() }),
      lookAtRecent: async (recent, signal) => {
        // A look that can't be made leaves the card as it is.
        const now = await client.lookAtRecent?.(recent, signal).catch(() => null);
        if (now) set((s) => ({ recents: s.recents.map((r) => (r.id === now.id ? { ...now, openedAt: r.openedAt } : r)) }));
      },
      goHome: (intent) => {
        set({ screen: "home", playing: false, toast: carried(null), homeIntent: intent ?? null });
        void get().loadHome();
      },
      chooseProject: async () => {
        // The browser's own dialog (the demo) belongs to Home's file input.
        if (!client.pickProjectPath) return get().goHome("open");
        if (choosing || get().busy) return;
        choosing = true;
        try {
          const path = await client.pickProjectPath();
          if (path) get().goHome({ path });
        } catch (e) {
          get().notify(plainError(e).text);
        } finally {
          choosing = false;
        }
      },
      // Home's entries run one at a time: a second one while busy would leave a project behind and clear busy early.
      openProject: async (id) => {
        if (get().busy) return;
        set({ busy: "Opening project…", homeError: null });
        try {
          // Back in the version it was left in. That one gone or unreadable, the film opens on main, and says so.
          const last = versionOf(id) === MAIN && client.versions ? saved(VERSION_KEY + id) : null;
          let lost: string | null = null;
          const there = last && last !== MAIN ? await client.openProject(versionId(id, last), { quick: true }).catch((e: unknown) => ((lost = plainError(e).text), null)) : null;
          await enterProject(there ?? (await client.openProject(id, { quick: true })));
          if (lost) set({ toast: { id: ++toastId, text: `“${titleOf(last!)}”, the version you had open, didn’t open. This is the main version.`, undoable: false, keep: true, detail: lost, detailLabel: "Why:" } });
          // The timeline is up; now what of its media is there.
          void get().lookAgain();
        } catch (e) {
          // The engine's words for a damaged file or some other kind of file ("not a .toma project file") name none.
          // But where a save that was cut off left its journal beside it, they say what is there and what to do (store/left.rs).
          const unreadable = (e as { code?: unknown }).code === "corrupt" && !/-journal\b/.test((e as Error).message);
          set({ homeError: unreadable ? `Tomada can’t read ${id.split("/").pop()}. It isn’t a Tomada project, or it’s damaged.` : (e as Error).message });
        } finally {
          set({ busy: null });
        }
      },
      reopen: async () => {
        const p = get().project;
        if (!p) return;
        try {
          let lost: string | null = null;
          const project = await client.openProject(p.id, { quick: true }).catch((e: unknown) => {
            // The film is there still, if not this scene of it.
            if (sceneOf(p.id) !== null) return client.openProject(filmOf(p.id), { quick: true });
            if (versionOf(p.id) === MAIN) throw e;
            // The film is there still, if not this version of it.
            lost = plainError(e).text;
            return client.openProject(versionId(p.id, MAIN), { quick: true });
          });
          const title = titleOf(versionOf(p.id), get().versions.find((v) => v.name === versionOf(p.id))?.title);
          await enterProject(project);
          if (lost) set({ toast: { id: ++toastId, text: `“${title}” didn’t open again. This is the main version.`, undoable: false, keep: true, detail: lost, detailLabel: "Why:" } });
          void get().lookAgain();
        } catch (e) {
          get().goHome();
          set({ homeError: `${p.name} didn’t open again. ${plainError(e).text}` });
        }
      },
      namingScene: false,
      sceneClip: null,
      footage: null,
      cancelFootage: (closing) => {
        footageAbort?.abort(closing ? "closing" : undefined);
        return footageJob;
      },
      hearFilm: false,
      setHearFilm: (on) => {
        const p = get().project;
        if (p) save(HEAR_KEY + fileOf(p.id), on ? "1" : "0");
        set((s) => ({ hearFilm: on, ...(s.toast?.offer === "hearFilm" ? { toast: null } : {}) }));
      },
      effectsAsk: null,
      openScene: async (scene, clipId) => {
        const from = get().project;
        if (!from || sceneOf(from.id) === scene) return false;
        if (get().picking) {
          get().notify("Finish or cancel picking for the chat first.");
          return false;
        }
        // As between versions: nothing that was begun here may be left to end there.
        const unsaved = await get().settle();
        if (unsaved) {
          get().notify(unsaved);
          return false;
        }
        const to = sceneId(from.id, scene);
        const opened = await serial(async () => {
          const now = get().project;
          if (now?.id !== from.id) return false;
          try {
            const next = await client.openProject(to, { quick: true });
            const { frame, zoom, selectedClipIds } = get();
            const film = wholeFilm(next);
            // Shown in several places it is the one it was opened by, else the one under the playhead.
            const placed = (id: Id | null, by: Id | null | undefined, at: Frames | null) => {
              const all = id === null ? [] : scenesIn(film).filter((s) => s.scene.id === id);
              return all.find((s) => s.clip.id === by) ?? all.find((s) => at !== null && s.clip.start <= at && at < s.clip.start + s.clip.duration) ?? all[0];
            };
            const was = placed(sceneOf(now.id), get().sceneClip, null);
            if (!was) filmLeft = { id: now.id, zoom, selectedClipIds };
            // The same picture: from its place in the film to its own time, and back.
            const at = was ? was.clip.start + Math.min(Math.max(0, frame - was.clip.sourceIn), was.clip.duration - 1) : frame;
            const is = placed(scene, clipId, sceneOf(now.id) === null ? frame : null);
            if (is && is.scene.runs === 0 && is.clip.sourceIn === 0 && is.clip.duration === Math.round(EMPTY_SECONDS * film.fps)) begun.set(to, { clipId: is.clip.id, duration: is.clip.duration });
            const into = is && at >= is.clip.start && at < is.clip.start + is.clip.duration ? is.clip.sourceIn + at - is.clip.start : 0;
            const back = filmLeft?.id === to ? filmLeft : null;
            await enterProject(next, null, false, false, scene === null ? { frame: Math.min(at, sequenceDuration(film)), ...(back ? { zoom: back.zoom, selectedClipIds: back.selectedClipIds.filter((id) => film.clips.some((c) => c.id === id)) } : {}) } : { frame: Math.min(into, sequenceDuration(next.sequence)), zoom: 1 });
            set({ sceneClip: is?.clip.id ?? null });
            void get().lookAgain();
            return get().project?.id === to;
          } catch (e) {
            get().notify(`${scene === null ? "The film" : "That scene"} didn’t open. ${plainError(e).text}`);
            return false;
          }
        });
        // A scene without a sound of its own, where somebody speaks in the film: that it can be heard is said once.
        const s = get();
        const place = opened && scene !== null && s.project && client.previewFilm ? filmHere(s.project, s.sceneClip) : null;
        if (place && saved(HEAR_KEY + fileOf(to)) === null && !s.project!.film!.scenes!.find((x) => x.id === scene)?.sounds && filmVoice(s.project!.film!, place).length) {
          save(HEAR_KEY + fileOf(to), "0");
          set({ toast: { id: ++toastId, text: "This scene has no sound of its own. You can hear the film here.", undoable: false, offer: "hearFilm", projectId: to } });
        }
        if (opened && scene === null)
          for (const s of scenesIn(get().project!.sequence)) {
            const id = sceneId(to, s.scene.id);
            const first = begun.get(id);
            if (!first || s.scene.runs === 0) continue;
            begun.delete(id);
            // Trimmed since by hand, or by an agent: then it is as long as they want it.
            if (s.clip.id === first.clipId && s.clip.duration === first.duration && s.clip.sourceIn === 0) await giveRoom(s);
          }
        return opened;
      },
      fitScene: async (clipId) => {
        const seq = get().project?.sequence;
        const s = scenesIn(seq).find((x) => x.clip.id === clipId);
        if (!seq || !s) return false;
        return changeScene({ type: "fitScene", clipId }, fitSaid(s, seq.fps), `Fit scene ${s.n}`);
      },
      addSceneSound: async (clipId) => {
        const seq = get().project?.sequence;
        const s = scenesIn(seq).find((x) => x.clip.id === clipId);
        return !!seq && !!s && changeScene({ type: "sceneSound", clipId, track: soundRowFor(seq, s.clip) }, `The film plays the sound of scene ${s.n} now.`, `Add the sound of scene ${s.n}`);
      },
      renameScene: async (id, name) => {
        const p = get().project;
        if (!p) return "No project is open.";
        const op = { type: "nameScene" as const, id, name };
        const label = "Rename scene";
        if (sceneOf(p.id) === null) return get().tryEdit(op, `Named the scene ${name}`, label, p.id);
        // Its name is the film's, not something inside it.
        return serial(async () => {
          try {
            const r = await client.applyEdit(filmOf(p.id), op, label);
            set((s) => (s.project && filmOf(s.project.id) === filmOf(p.id) ? { project: sceneOf(s.project.id) === null ? { ...s.project, sequence: r.sequence } : { ...s.project, film: r.sequence } } : {}));
            return null;
          } catch (e) {
            return plainError(e).text;
          }
        });
      },
      sceneImport: false,
      makeScene: async () => {
        const s = get();
        const p = s.project;
        if (!p) return false;
        const why = s.unsupported("makeScene") ?? (sceneOf(p.id) === null ? null : "A scene can’t hold another scene yet. Go back to the film first.");
        if (why) return s.notify(why), false;
        const { sequence: seq, media } = p;
        const group = partNamed(seq, s.selectedPart)?.path;
        const clipIds = group === undefined ? withLinked(seq, s.selectedClipIds) : [];
        const chosen = chosenFor(seq, clipIds, group);
        const no = makeProblem(seq, chosen, (c) => clipName(media, c, "A clip"));
        if (no) return s.notify(no), false;
        const first = chosen.clips.find((c) => seq.tracks.find((t) => t.id === c.trackId)?.ref.startsWith("V"));
        // Its group's name, or that of its first file: something to know it by until it gets one.
        const name = (group ?? (first && clipName(media, first).replace(/\.[^.]+$/, "")) ?? "New scene").slice(0, 60);
        const [id, clipId] = [uid("scene"), uid("c")];
        const count = new Set(chosen.clips.map((c) => c.linkId ?? c.id)).size;
        const what = group ?? (count === 1 ? "1 clip" : `${count} clips`);
        if (!(await s.edit({ type: "makeScene", id, clipId, name, clipIds, ...(group === undefined ? {} : { group }) }, `Made a scene of ${what}`, "Make a scene", p.id))) return false;
        const made = get().project?.sequence;
        const clip = made?.clips.find((c) => c.id === clipId);
        if (made && clip) get().selectClips(withLinked(made, [clip.id]));
        return true;
      },
      takeSceneApart: async (clipId) => {
        const s = get();
        const p = s.project;
        const placed = scenesIn(p?.sequence).find((x) => x.clip.id === clipId);
        if (!p || !placed) return false;
        const why = s.unsupported("apartScene") ?? (placed.scene.runs === 0 ? "Nothing is in it yet." : apartProblem(p.sequence, placed.clip));
        if (why) return s.notify(why), false;
        const before = new Set(partsOf(p.sequence).map((x) => x.path));
        const cut = placed.clip.sourceIn > 0 || beyond(placed) > 0;
        if (!(await s.edit({ type: "apartScene", clipId }, `Took scene ${placed.n} apart. What was in it is a group now${cut ? ", without what its place cut off" : ""}`, `Take scene ${placed.n} apart`, p.id))) return false;
        const seq = get().project?.sequence;
        const made = seq && partsOf(seq).find((x) => !before.has(x.path));
        if (made) get().selectPart(made.path);
        return true;
      },
      importScenes: async (from) => {
        const p = get().project;
        if (!p) return "No project is open.";
        if (!from.length) return null;
        const files = new Map(from.flatMap((f) => f.fit.copies ?? []).map((c) => [c.hash, c.bytes]));
        if (!files.size) return bringIn(from, get().frame);
        if (!client.copyFootage) return "This version of Tomada can’t bring in projects from another folder.";
        const busy = get().exporting ? "It waits until your export is done." : get().projectCopy?.status === "running" ? "It waits until your project is copied." : get().footage ? "It waits until the files before it are copied." : null;
        if (busy) return busy;
        const { problem } = planImports(p, from, get().frame);
        if (problem) return problem;
        // Nothing waits for it: where the scenes go is where the playhead was when they were asked for.
        footageJob = copyFirst(p, from, get().frame, [...files.values()].reduce((a, b) => a + b, 0));
        return null;
      },
      newScene: async () => {
        const p = get().project;
        if (!p || sceneOf(p.id) !== null) return false;
        const { at } = newSceneAt(p.sequence, get().frame);
        const id = uid("scene");
        const made = await changeScene({ type: "addScene", id, clipId: uid("c"), name: "New scene", at, duration: Math.round(EMPTY_SECONDS * p.sequence.fps) }, "Made a scene.", "New scene");
        if (!made || !(await get().openScene(id))) return false;
        set({ namingScene: true });
        return true;
      },
      openVersion: async (name, auto = false) => {
        const from = get().project;
        if (!from) return false;
        const to = versionId(from.id, name);
        if (to === from.id) return true;
        if (get().picking) {
          if (!auto) get().notify("Finish or cancel picking for the chat first.");
          return false;
        }
        // Nothing that was begun in this version may be left to end in the other: a drag, a typed value, an edit on its way.
        if (auto) await handsOff();
        const unsaved = await get().settle();
        if (unsaved) {
          get().notify(unsaved);
          return false;
        }
        return serial(async () => {
          // Another of them opened meanwhile by the person: the one they asked for last. The chat's own only where it was asked for.
          const now = get().project;
          if (!now || (auto ? now.id !== from.id : fileOf(now.id) !== fileOf(from.id))) return false;
          if (now.id === to) return true;
          try {
            await enterProject(await client.openProject(to, { quick: true }));
            void get().lookAgain();
            return get().project?.id === to;
          } catch (e) {
            get().notify(`That version didn’t open. ${plainError(e).text}`);
            return false;
          }
        });
      },
      newVersion: async (title) => {
        const p = get().project;
        if (!p || !client.createVersion) return "This Tomada’s engine can’t make versions.";
        const unsaved = await get().settle();
        if (unsaved) return unsaved;
        try {
          const id = await here(null, () => client.createVersion!(p.id, title));
          if (!id) return "Another project is open now.";
          showVersions(p.id);
          if (await get().openVersion(versionOf(id))) set({ toast: { id: ++toastId, text: `This is “${title}”. The version you had stays as it is.`, undoable: false, names: versionOf(id) } });
          return null;
        } catch (e) {
          return plainError(e).text;
        }
      },
      renameVersion: async (name, title) => {
        const p = get().project;
        if (!p || !client.renameVersion) return "This Tomada’s engine can’t rename versions.";
        try {
          await client.renameVersion(versionId(p.id, name), title);
          if (get().project && fileOf(get().project!.id) === fileOf(p.id)) showVersions(p.id);
          return null;
        } catch (e) {
          return plainError(e).text;
        }
      },
      useAsMain: async () => {
        const p = get().project;
        if (!p || !client.useVersion || versionOf(p.id) === MAIN) return false;
        const name = versionOf(p.id);
        const title = titleOf(name, get().versions.find((v) => v.name === name)?.title);
        // On main itself, as an edit there: so one Undo takes it back.
        if (!(await get().openVersion(MAIN))) return false;
        return here(false, async () => {
          const main = get().project!;
          const mine = session;
          let r: EditResult | null;
          try {
            r = await client.useVersion!(main.id, name);
          } catch (e) {
            if (sameSession(mine, main.id)) await failed(main.id, e);
            return false;
          }
          if (!sameSession(mine, main.id)) return false;
          if (!r) set({ toast: { id: ++toastId, text: `The main version is like “${title}” already.`, undoable: false, names: name } });
          else applyResult(r, { saveState: { kind: "saved", at: Date.now() }, toast: { id: ++toastId, text: `The main version is now like “${title}”`, undoable: true, projectId: main.id, names: name } });
          return true;
        });
      },
      createProject: async (name, folder, settings) => {
        // Errors propagate so the dialog can show them inline and keep the input. One at a time, like
        // every Home entry: the dialog (Ctrl+N) sits outside Home's inert sections, so a create during a
        // slow open would be replaced when the open lands, and left in Recent.
        if (get().busy) throw new Error("A project is still opening. Try again when it’s done.");
        set({ busy: "Creating project…", homeError: null });
        try {
          await enterProject(await client.createProject({ name, folder, ...(settings ? { settings } : {}) }), null, true);
        } finally {
          set({ busy: null });
        }
      },
      createFromFiles: async (files) => {
        if (get().busy) return;
        set({ busy: `Importing ${files.length} ${files.length === 1 ? "file" : "files"}…`, homeError: null });
        const mine = session;
        try {
          const { project, result } = await client.createProjectFromFiles(files);
          // Another project was opened while these files were importing: keep it, don't jump away.
          // The new project stays in Recent for later.
          if (mine !== session) return;
          await enterProject(project, result, true);
          // One is on the timeline already; several go there one after another, in the order they were chosen.
          if (files.length > 1 && project.media.length) await get().placeAssets(project.media.map((m) => m.id), 0);
        } catch (e) {
          set({ homeError: (e as Error).message });
        } finally {
          set({ busy: null });
        }
      },
      createFromPaths: async (paths) => {
        // One at a time: a second drop while Home is busy would create a project the first then jumps past, left empty.
        if (!paths.length || get().busy) return;
        set({ busy: `Importing ${paths.length} ${paths.length === 1 ? "file" : "files"}…`, homeError: null });
        const mine = session;
        // Characters a project name can't hold become spaces ("Interview: take 2.mov" starts "Interview take 2");
        // nothing usable left is "Untitled". safeFileName then covers Windows' reserved names.
        const raw = (paths[0]!.split(/[\\/]/).pop() ?? "").replace(/\.[^.]*$/, "");
        const spaced = raw.replace(/[\\/:*?"<>|\u0000-\u001f]/g, " ").replace(/\s+/g, " ").trim().replace(/[. ]+$/, "");
        const stem = safeFileName(spaced || "Untitled");
        try {
          // Never replace a project file: take the next free "<name> 2", "<name> 3"…
          let project: Project | null = null;
          for (let n = 1; !project; n++) {
            try {
              project = await client.createProject({ name: n === 1 ? stem : `${stem} ${n}`, folder: client.defaultFolder });
            } catch (e) {
              if (n >= 50 || !/already exists/i.test((e as Error).message)) throw e;
            }
          }
          if (mine !== session) return;
          await enterProject(project, null, true);
          const result = await get().importDroppedPaths(paths);
          const ids = [...new Set(result?.imported.map((a) => a.id) ?? [])];
          // One after another, in the order they were chosen.
          if (ids.length) await get().placeAssets(ids, 0);
        } catch (e) {
          set({ homeError: plainError(e).text });
        } finally {
          set({ busy: null });
        }
      },
      removeRecent: async (id) => {
        await client.removeRecent(id);
        set({ recents: await client.listRecents() });
      },
      undoRemoveRecent: async (recent) => {
        await client.restoreRecent(recent);
        set({ recents: await client.listRecents() });
      },
      importFiles: async (files) => {
        const p = get().project;
        if (!p) return null;
        return mergeImport(p.id, await whileAdding(client.importFiles(p.id, files)));
      },
      nativeImport: () => client.pickAndImport !== undefined,
      importDroppedPaths: async (paths) => {
        const p = get().project;
        if (!p) return null;
        if (!client.importDroppedPaths) {
          const reason = "Dropped files can only be imported in the desktop app.";
          return mergeImport(p.id, { imported: [], rejected: paths.map((path) => ({ name: path.split(/[\\/]/).pop() || path, reason })) });
        }
        try {
          return mergeImport(p.id, await whileAdding(client.importDroppedPaths(p.id, paths)));
        } catch (e) {
          return mergeImport(p.id, { imported: [], rejected: [{ name: "Import", reason: (e as Error).message }] });
        }
      },
      mediaFix: (asset) =>
        asset.asks ? (client.answerOutsideMedia ? "allow" : null) : (asset.status === "noPreview" || (asset.outside && asset.status === "ready")) && client.copyMediaIn ? "copy" : asset.status === "missing" && client.locateMedia ? "locate" : null,
      answerOutsideMedia: async (assetIds, allow) => {
        const p = get().project;
        if (!p || !client.answerOutsideMedia) return false;
        try {
          const { media, note } = await client.answerOutsideMedia(p.id, assetIds, allow);
          set((s) => (s.project?.id === p.id ? { project: { ...s.project, media } } : {}));
          if (note) get().notify(note);
          return true;
        } catch (e) {
          // Not allowed, then: the question must not stay in the way. Media still offers it.
          set((s) => (s.project?.id === p.id ? { project: { ...s.project, media: s.project.media.map((m) => (m.asks && assetIds.includes(m.id) ? { ...m, asks: { ...m.asks, refused: true } } : m)) } } : {}));
          get().notify(plainError(e).text);
          return false;
        }
      },
      lookAgain: async () => {
        const p = get().project;
        const media = p && (await client.lookAgain?.(p.id).catch(() => null));
        if (!media) return;
        const [asked, found] = [new Map(p.media.map((m) => [m.id, m])), new Map(media.map((m) => [m.id, m]))];
        // Not over a file that changed meanwhile, as one just allowed or relinked; the others have their answer.
        set((s) => (s.project?.id === p.id ? { project: { ...s.project, media: s.project.media.map((m) => (asked.get(m.id) === m ? (found.get(m.id) ?? m) : m)) } } : {}));
      },
      fixMedia: async (assetId) => {
        const p = get().project;
        const asset = p?.media.find((m) => m.id === assetId);
        const how = asset && get().mediaFix(asset);
        if (!p || !asset || !how) return false;
        if (how === "allow") return get().answerOutsideMedia([assetId], true);
        // The relink is a commit the live refresh sees too; its "Updated" must not cover what happened here (L16).
        const say = (text: string, detail?: string) => set({ toast: { id: ++toastId, text, undoable: false, keep: true, ...(detail ? { detail } : {}) } });
        try {
          const fixed = await whileAdding(how === "copy" ? client.copyMediaIn!(p.id, assetId) : client.locateMedia!(p.id, assetId));
          if (!fixed) return false;
          if (fixed.id !== assetId) {
            // Other contents: the engine added it as new media (or had it already) and the original is unchanged.
            const known = p.media.some((m) => m.id === fixed.id);
            set((s) => (s.project?.id === p.id ? { project: { ...s.project, media: withMedia(s.project.media, [fixed]) } } : {}));
            const still = asset.status === "missing" ? "is still missing" : "still can’t play here";
            say(`${fixed.name} isn’t the same file as ${asset.name}, so ${asset.name} ${still}. ${fixed.name} ${known ? "is already in Media" : "was added to Media"}.`);
            return false;
          }
          set((s) => (s.project?.id === p.id ? { project: { ...s.project, media: s.project.media.map((m) => (m.id === assetId ? fixed : m)) } } : {}));
          say(how === "copy" ? `Copied ${asset.name} into the workspace. It plays and exports from there.` : `Found ${asset.name}. Its clips play from there.`);
          return true;
        } catch (e) {
          console.warn("Tomada: couldn't relink media", e);
          const plain = plainError(e);
          say(plain.own ? plain.text : `Couldn’t relink ${asset.name}. ${plain.text}`, plain.detail);
          return false;
        }
      },
      pickAndImport: async () => {
        const p = get().project;
        if (!p || !client.pickAndImport) return null;
        const result = await whileAdding(client.pickAndImport(p.id));
        return result && mergeImport(p.id, result);
      },

      // For the version on screen as it is asked for: by the time its turn comes, another may be.
      edit: (op, label, undoLabel, project = get().project?.id) => {
        waiting++;
        const mine = session;
        return serial(() => runEdit(op, label, undoLabel, undefined, project, mine)).finally(() => waiting--);
      },
      tryEdit: async (op, label, undoLabel, project = get().project?.id) => {
        waiting++;
        let why: string | null = null;
        const mine = session;
        await serial(() => runEdit(op, label, undoLabel, (said) => (why = said), project, mine)).finally(() => waiting--);
        return why;
      },
      editsWaiting: () => waiting,
      holdDraft: (commit, left, drop) => {
        const draft = { commit, left, drop };
        drafts.add(draft);
        return () => void drafts.delete(draft);
      },
      holdForm: (says) => {
        forms.add(says);
        return () => void forms.delete(says);
      },
      settle: async () => {
        await Promise.all([...drafts].map((d) => d.commit()));
        await serial(async () => {});
        await sharingSaved();
        // A field that was being saved already hears of it just after its edit is through.
        await new Promise((r) => setTimeout(r));
        return [...drafts].map((d) => d.left()).find((text) => text !== null) ?? null;
      },
      busyWith: () => {
        const s = get();
        if (s.exporting) return "It waits until your export is done.";
        if (s.projectCopy?.status === "running") return "It waits until your project is copied.";
        if (s.footage) return "It waits until the files for your scenes are copied.";
        if (everyChat().some((c) => agentWorking(c.messages))) return "It waits until the chat is done.";
        if (s.captionJob?.status === "running") return "It waits until your captions are done.";
        // Home says itself what it does: a project being made from files, or opened.
        if (adding) return "It waits until your files are added.";
        if (s.busy) return "It waits until your project is open.";
        return null;
      },
      unsent: () => {
        for (const says of forms) {
          const lost = says();
          if (lost) return lost;
        }
        return everyChat().some((c) => c.draft.trim() || c.draftReferences.length) ? "You haven’t sent your message in the chat yet. A restart clears it." : null;
      },
      chatted: () => everyChat().some((c) => c.messages.length > 0),
      layersBack: (layers) => hand.back(layers),
      saveSettings: (patch) => {
        // Typed for the project on screen now: by the time its turn comes, another may have been opened.
        const [meant, begun] = [get().project?.id, session];
        return serial(async () => {
          const p = get().project;
          if (!p) throw new Error("No project is open.");
          if (p.id !== meant || begun !== session) throw new Error("Another project is open now. Nothing was saved.");
          const mine = session;
          let r: EditResult;
          try {
            // They are the film's, also while one of its scenes is open.
            r = await client.applyEdit(filmOf(p.id), { type: "settings", patch }, "Change project settings");
          } catch (e) {
            const err = e as { code?: string; message?: string };
            if (err.code === "stale_revision") {
              await reload(p.id).catch(() => {});
              throw new Error("This project changed elsewhere. The latest version is shown; try again.");
            }
            throw new Error(settingsRefusal(p, err.message ?? "") ?? plainError(e).text);
          }
          if (!sameSession(mine, p.id)) return;
          // Nothing changed (a trailing space, 1:30 for 01:30): no step, so no toast whose Undo would take back another edit.
          if (r.changed === false) return;
          if (sceneOf(p.id) !== null) {
            // Undo is of the scene here, so none is offered beside this.
            if (await reload(p.id)) get().notify("Project settings changed");
            return;
          }
          applyResult(r, {
            saveState: client.mode === "demo" ? { kind: "unsaved" } : { kind: "saved", at: Date.now() },
            toast: { id: ++toastId, text: "Project settings changed", undoable: true, projectId: p.id },
          });
        });
      },
      placeAssets: (assetIds, start, target) => here(null, () => runPlace(assetIds, start, target)),
      dropFilesOnTimeline: async (paths, start, target) => {
        const p = get().project;
        if (!p) return null;
        const mine = session;
        const result = await get().importDroppedPaths(paths);
        if (!result || !sameSession(mine, p.id)) return null;
        if (result.imported.length === 0) {
          // The Media panel lists every refusal; say the gist where the drop happened.
          const first = result.rejected[0];
          get().notify(first ? `Nothing placed: ${first.name} wasn’t imported. ${first.reason}` : "Nothing placed: no files were imported.");
          return null;
        }
        // Importing the same bytes twice gives one asset: place it once, in dropped order.
        const ids = [...new Set(result.imported.map((a) => a.id))];
        return get().placeAssets(ids, start, target);
      },
      // In the edit queue, so the app's own edit in flight is never mistaken for someone else's.
      syncExternal: () =>
        serial(async () => {
          const p = get().project;
          if (!p || !client.changedElsewhere) return false;
          const mine = session;
          try {
            if ((!(await client.changedElsewhere(p.id)) && filmsAt(p.id) === films) || !sameSession(mine, p.id)) return false;
            if (!(await reload(p.id))) return false;
          } catch {
            return false; // the next check tries again
          }
          // Never over an export in progress, a result with Details (where an export went, why it failed) or a
          // recovery outcome (Copy into workspace, Locate…).
          // A plain or Undo status is replaced: its Undo would now take back the agent's edit. That holds for an Undo
          // status with Details too (an edit's commit notes).
          set((s) =>
            s.toast && (s.toast.startedAt !== undefined || s.toast.keep || (s.toast.detail && !s.toast.undoable))
              ? {}
              : { toast: { id: ++toastId, text: "Updated from agent", undoable: false } },
          );
          refreshHistory();
          return true;
        }),
      undo: () => here(false, runUndo),
      redo: () => here(false, runRedo),
      bringBack: (keep) => here(false, () => runBringBack(keep)),
      goTo: (step, name) => here(false, () => runGoTo(step, name)),
      insertMedia: (assetId, at) => here(false, () => runInsert(assetId, at)),
      insertAtPlayhead: async (assetId) => {
        const added = await get().insertMedia(assetId, { start: get().frame });
        // Show the timeline the clip landed on; timeline playback, if running, carries on.
        if (added && get().playTarget === "source") get().backToTimeline();
        return added;
      },
      // A running export's or copy's status stays until it ends, and comes back when a status that replaced it goes.
      dismissToast: () => set({ toast: readAt(workToast(), shownId()) }),
      openExport: () => {
        const s = get();
        if (!s.project) return;
        // Pressed again with the card up on a result: the result is put away, and Export opens on the form.
        if (s.exportOpen && !s.exporting && s.projectCopy?.status !== "running") s.closeExport();
        set({ exportOpen: true });
      },
      // A finished export shows until the dialog is closed on it; one finishing while closed shows on reopening.
      closeExport: () => set((s) => ({ exportOpen: false, ...(s.exporting ? {} : { lastExport: null }), ...(s.projectCopy?.status === "running" ? {} : { projectCopy: null }) })),
      exportVideo: async (options) => {
        const s = get();
        // The film, also while one of its scenes is open.
        const p = s.project && filmProject(s.project);
        if (!p || s.exporting) return null;
        const why = client.unsupported("export") ?? (client.exportVideo ? null : "This version of Tomada can’t export.");
        if (why) {
          s.notify(why);
          return null;
        }
        if (s.projectCopy?.status === "running") {
          s.notify("Wait until the editable copy is done, or cancel it.");
          return null;
        }
        // A client that exports in an engine of its own keeps editing, and can cancel; otherwise edits wait.
        const apart = !!client.backgroundExport;
        const abort = apart ? new AbortController() : null;
        exportAbort = abort;
        // Said now: once another project is open, its versions aren't known any more.
        const film = filmName(p);
        exportToast = apart
          ? { id: ++toastId, text: "Later edits won’t be included.", undoable: false, startedAt: Date.now(), cancellable: true, from: p.id, elsewhere: `Exporting ${film}.` }
          : { id: ++toastId, text: `Exporting ${film}… Edits wait until it’s done.`, undoable: false, startedAt: Date.now() };
        set({ exporting: true, exportJob: { project: p, asked: options ?? {} }, exportProgress: null, exportStartedAt: null, lastExport: null, toast: exportToast });
        try {
          const onProgress = (progress: ExportProgress) =>
            set((st) => ({ exportProgress: progress, ...(st.exportStartedAt === null ? { exportStartedAt: Date.now() } : {}) }));
          const r = await client.exportVideo!(p.id, { onProgress, ...(abort ? { signal: abort.signal } : {}), ...options });
          // The dialog shows it on its own project; the status says so wherever the user is by now.
          if (filmOf(get().project?.id ?? "") === p.id) set({ lastExport: r });
          const notes = r.warnings.length ? `\n\nNotes from the engine:\n${r.warnings.join("\n")}` : "";
          const said = `Exported ${r.fileName}.${r.fast === false ? ` ${NOT_FAST}` : ""}`;
          sayOutcome("ok", p.id, said, said, {
            detail: `${r.path}\n\n${r.width}×${r.height}, ${formatSeconds(r.seconds)}, rendered in ${formatSeconds(r.elapsedMs / 1000)}.${notes}`,
            detailLabel: "Saved to:",
          });
          return r;
        } catch (e) {
          console.warn("Tomada: the export failed", e);
          const plain = plainError(e);
          const code = (e as { code?: unknown } | null)?.code;
          // The generic render/timeout sentences talk about a frame or a change; an export needs its own.
          const words = apart ? EXPORT_FAILED_APART : EXPORT_FAILED;
          const text = typeof code === "string" && code in words ? words[code]! : plain.own ? plain.text : `Couldn’t export. ${plain.text}`;
          sayOutcome(code === "cancelled" ? "ok" : "failed", p.id, text, code === "cancelled" ? text : `${film}: ${text}`, plain.detail ? { detail: plain.detail } : {});
          return null;
        } finally {
          if (exportAbort === abort) exportAbort = null;
          exportToast = null;
          set({ exporting: false, exportProgress: null, exportStartedAt: null });
        }
      },
      cancelExport: () => exportAbort?.abort(),
      copyProject: async (folder) => {
        const s = get();
        const p = s.project && filmProject(s.project);
        if (!p || s.exporting || s.projectCopy?.status === "running") return;
        const why = client.unsupported("exportProject") ?? (client.exportProject ? null : "This version of Tomada can’t make an editable copy.");
        if (why) return s.notify(why);
        const abort = new AbortController();
        copyAbort = abort;
        const base = { projectId: p.id, folder };
        // The dialog shows how it went; with the dialog closed, on Home or on another project, the status does.
        const end = (copy: ProjectCopy | null, text: string, elsewhere = text) => {
          set({ projectCopy: copy });
          if (!get().exportOpen || !onFilm(p.id)) sayOutcome(copy?.status === "failed" ? "failed" : "ok", p.id, text, elsewhere);
          else if (get().toast === copyToast) set({ toast: null });
          copyToast = null;
        };
        copyToast = {
          id: ++toastId,
          text: client.backgroundExport ? `Copying ${p.name}. Later edits won’t be included.` : `Copying ${p.name}… Edits wait until it’s done.`,
          undoable: false,
          startedAt: Date.now(),
          cancellable: true,
          from: p.id,
          elsewhere: `Copying ${p.name}.`,
        };
        set({ projectCopy: { ...base, status: "running", progress: null }, toast: copyToast });
        try {
          const onProgress = (progress: ExportProgress) => !abort.signal.aborted && set({ projectCopy: { ...base, status: "running", progress } });
          const result = await client.exportProject!(p.id, folder, { signal: abort.signal, onProgress });
          end({ ...base, status: "done", result }, `Made an editable copy of ${p.name}: ${folder}.`);
        } catch (e) {
          if (abort.signal.aborted) return end(null, "Copy cancelled. Nothing was saved.");
          console.warn("Tomada: the project copy failed", e);
          const err = e as { code?: unknown; originals?: LackingOriginal[] } | null;
          const error = (typeof err?.code === "string" && COPY_FAILED[err.code]) || plainError(e).text;
          const originals = err?.originals;
          // A file that has gone since the project was opened shows missing in Media too, where Locate finds it.
          const gone = new Set(originals?.filter((o) => !o.changed).map((o) => o.assetId));
          if (gone.size) set((st) => (st.project && filmOf(st.project.id) === p.id ? { project: { ...st.project, media: st.project.media.map((m) => (gone.has(m.id) ? { ...m, status: "missing" as const } : m)) } } : {}));
          // Export shows which originals, but only on this project; anywhere else the status names them itself.
          let [why, whyElsewhere] = [error, error];
          if (originals?.length) {
            const lost = originals.filter((o) => !o.changed);
            const what = lost.length ? "Original media is missing" : "Original media has changed since it was imported";
            const names = (lost.length ? lost : originals).map((o) => p.media.find((m) => m.id === o.assetId)?.name ?? "a file").join(", ");
            why = `${what}. Open Export to ${lost.length ? "find it" : "see which"}.`;
            whyElsewhere = `${what}: ${names}.`;
          }
          end({ ...base, status: "failed", error, ...(originals ? { originals } : {}) }, `Couldn’t make the editable copy. ${why}`, `Couldn’t make the editable copy of ${p.name}. ${whyElsewhere}`);
        } finally {
          if (copyAbort === abort) copyAbort = null;
        }
      },
      cancelProjectCopy: () => copyAbort?.abort(),
      clearProjectCopy: () => set((s) => (s.projectCopy && s.projectCopy.status !== "running" ? { projectCopy: null } : {})),
      generateCaptions: async (trackId, language) => {
        const s = get();
        const p = s.project;
        if (!p || s.captionJob?.status === "running") return;
        if (p.sequence.captions?.locked) return s.notify("The captions track is locked.");
        const why = client.unsupported("transcribe") ?? (client.transcribe ? null : "This version of Tomada can’t make captions.");
        if (why) return s.notify(why);
        const mine = session;
        const abort = new AbortController();
        captionAbort = abort;
        const current = () => mine === session && captionAbort === abort;
        // The audio as it was sent: an edit to it during the job must still read as "Audio changed".
        const stamp = audioStamp(p.sequence, trackId);
        set({ captionJob: { trackId, language, status: "running", progress: null } });
        try {
          const onProgress = (progress: TranscribeProgress) => current() && set((st) => (st.captionJob ? { captionJob: { ...st.captionJob, progress } } : {}));
          const r = await client.transcribe!(p.id, { trackId, language }, { onProgress, signal: abort.signal });
          if (!current()) return;
          const seq = get().project!.sequence;
          const cues = "words" in r ? cuesFromWords(r.words, seq.fps) : [];
          if (!cues.length) return set({ captionJob: { trackId, language, status: "noSpeech", progress: null } });
          const track = seq.tracks.find((t) => t.id === trackId);
          const made = captionTrack(cues, { trackId, stamp });
          // Replacing keeps the look the captions had; the confirm before it is the panel's (18H).
          const captions = seq.captions ? { ...made, style: seq.captions.style, ...(seq.captions.hidden ? { hidden: true } : {}) } : made;
          const from = track ? `${track.ref} · ${ROLE_LABEL[track.role]}` : "the audio";
          const ok = await get().edit({ type: "setCaptions", captions }, `Made ${cues.length} captions from ${from}`, "Make captions");
          if (current()) set({ captionJob: ok ? null : { trackId, language, status: "failed", progress: null }, ...(ok ? { selectedCueId: null } : {}) });
        } catch (e) {
          if (!current()) return;
          if (abort.signal.aborted) return set({ captionJob: null });
          console.warn("Tomada: transcription failed", e);
          set({ captionJob: { trackId, language, status: "failed", progress: null, error: plainError(e).text } });
        } finally {
          if (captionAbort === abort) captionAbort = null;
        }
      },
      cancelCaptions: () => {
        captionAbort?.abort();
        captionAbort = null;
        set({ captionJob: null });
      },
      dismissCaptionJob: () => set((s) => (s.captionJob?.status === "running" ? {} : { captionJob: null })),
      selectCue: (selectedCueId) =>
        set({
          selectedCueId,
          ...(selectedCueId ? { selectedPart: null, selectedLayerIds: [], selectedClipIds: [], selectedCut: null, selectedTransitionId: null, transitionPreview: null, selectedKey: null, effectPreview: null, motionPreview: null } : {}),
        }),
      selectLayers: (selectedLayerIds, bar) =>
        set({
          selectedLayerIds,
          selectedLayerBar: bar ?? null,
          ...(selectedLayerIds.length ? { selectedPart: null, selectedClipIds: [], selectedCueId: null, selectedCut: null, selectedTransitionId: null, transitionPreview: null, selectedKey: null, effectPreview: null, motionPreview: null } : {}),
        }),
      selectPart: (selectedPart) =>
        set({
          selectedPart,
          ...(selectedPart !== null ? { selectedLayerIds: [], selectedClipIds: [], selectedCueId: null, selectedCut: null, selectedTransitionId: null, transitionPreview: null, selectedKey: null, effectPreview: null, motionPreview: null, selectedAssetId: null } : {}),
        }),
      openPart: (openedPart) => set({ openedPart }),
      revealSelection: () => set((s) => ({ reveals: s.reveals + 1 })),
      toggleLayerGroup: (key) => set((s) => ({ openLayerGroups: s.openLayerGroups.includes(key) ? s.openLayerGroups.filter((k) => k !== key) : [...s.openLayerGroups, key] })),
      unsupported: (cap) => client.unsupported(cap),
      unsupportedEdit: (op) => {
        const p = get().project;
        const lock = p && sceneOf(p.id) !== null ? sceneLock(wholeFilm(p), sceneOf(p.id)!) : null;
        if (lock) return lock;
        // One level for the whole mix: it is the film's.
        if (p && op.type === "master" && sceneOf(p.id) !== null) return "The level of the whole mix belongs to the film. Go back to the film to change it.";
        return (p && client.unsupportedEdit?.(op, p.sequence)) ?? null;
      },
      notify: (text, keep) => set({ toast: { id: ++toastId, text, undoable: false, ...(keep ? { keep } : {}) } }),

      selectClips: (clipIds, additive = false) =>
        set((s) => ({
          selectedPart: null,
          selectedLayerIds: [],
          selectedClipIds: additive ? Array.from(new Set([...s.selectedClipIds, ...clipIds])) : clipIds,
          // A preview belongs to the clip it was picked for; selecting another drops it (Cancel, nothing saved).
          ...(s.effectPreview && !clipIds.includes(s.effectPreview.clipId) && !additive ? { effectPreview: null } : {}),
          ...(s.motionPreview && !clipIds.includes(s.motionPreview.clipId) && !additive ? { motionPreview: null } : {}),
          // One selection at a time: clips, a cut, a transition or a caption.
          ...(clipIds.length ? { selectedCut: null, selectedTransitionId: null, transitionPreview: null, selectedCueId: null } : {}),
          // A selected key belongs to its clip.
          ...(s.selectedKey && !clipIds.includes(s.selectedKey.clipId) ? { selectedKey: null } : {}),
          // Nothing selected is nothing at all: not the file of the clip that was.
          selectedAssetId: s.project?.sequence.clips.find((c) => c.id === clipIds[0])?.assetId ?? (additive ? s.selectedAssetId : null),
        })),
      selectAsset: (id) => set({ selectedAssetId: id }),

      seek: (frame) => {
        const s = get();
        if (s.picking) return;
        if (s.playTarget === "source" && s.source) {
          const asset = s.project?.media.find((m) => m.id === s.source?.assetId);
          set({ source: { ...s.source, frame: clampFrame(frame, 0, Math.max(0, (asset?.duration ?? 1) - 1)) } });
        } else set({ frame: clampFrame(frame, 0, Math.max(0, duration())) });
      },
      step: (n) => {
        const s = get();
        if (s.picking) return;
        set({ playing: false });
        s.seek((s.playTarget === "source" && s.source ? s.source.frame : s.frame) + n);
      },
      // Picking freezes transport: nothing may start playback until it ends.
      setPlaying: (playing) => set((s) => (playing && s.picking ? {} : { playing })),
      togglePlay: () => set((s) => (s.picking ? {} : { playing: !s.playing })),
      previewSource: (assetId) =>
        set((s) => ({
          playTarget: "source",
          playing: false,
          selectedAssetId: assetId,
          source: s.source?.assetId === assetId ? s.source : { assetId, frame: 0, markIn: null, markOut: null },
        })),
      setSource: (patch) => set((s) => (s.source ? { source: { ...s.source, ...patch } } : {})),
      // Returning restores the existing edit position; nothing is inserted.
      backToTimeline: () => set({ playTarget: "timeline", playing: false }),
      setExpanded: (expanded) => set({ expanded }),

      setRowScale: (scale) => {
        const rowScale = Math.min(Math.max(scale, ROW_SCALE.min), ROW_SCALE.max);
        set({ rowScale });
        const id = get().project?.id;
        if (id) save(ROW_KEY + fileOf(id), String(rowScale));
      },
      setZoom: (zoom) => set({ zoom: Math.min(Math.max(zoom, 1), 64) }),
      toggleSnapping: () => set((s) => ({ snapping: !s.snapping })),
      setTool: (tool) => set({ tool }),

      // Leaving Effects, Transitions and Motion drops an unsaved preview: its Apply and Cancel go with it. From one to
      // another, the one that is left drops its own.
      setRailTool: (railTool) => set({ railTool, ...(!PREVIEWS.includes(railTool) ? { effectPreview: null, motionPreview: null, transitionPreview: null, selectedCut: null } : {}) }),
      setEffectPreview: (effectPreview) => set({ effectPreview }),
      setMotionPreview: (motionPreview) => set({ motionPreview }),
      selectCut: (selectedCut) =>
        set((s) => ({ ...toTransitions(s, selectedCut), selectedCut, transitionPreview: null, ...(selectedCut ? { selectedPart: null, selectedLayerIds: [], selectedClipIds: [], selectedTransitionId: null, selectedCueId: null, effectPreview: null, motionPreview: null } : {}) })),
      selectTransition: (selectedTransitionId) =>
        set((s) => ({ ...toTransitions(s, selectedTransitionId), selectedTransitionId, transitionPreview: null, ...(selectedTransitionId ? { selectedPart: null, selectedLayerIds: [], selectedClipIds: [], selectedCut: null, selectedCueId: null, effectPreview: null, motionPreview: null } : {}) })),
      setTransitionPreview: (transitionPreview) => set({ transitionPreview }),
      selectKey: (selectedKey) => set({ selectedKey }),
      toggleKeyLanes: (trackId) => set((s) => ({ keyLanes: s.keyLanes.includes(trackId) ? s.keyLanes.filter((id) => id !== trackId) : [...s.keyLanes, trackId] })),
      setMixerOpen: (mixerOpen) => set({ mixerOpen }),
      setDockTab: (tab) => useLayout.getState().focusPanel(tab),

      newChat: () => {
        const chat = blankChat(get().chats.length + 1);
        set((s) => ({ chats: [chat, ...s.chats], activeChatId: chat.id, picking: null }));
        useLayout.getState().focusPanel("agent");
      },
      switchChat: (id) => set({ activeChatId: id, picking: null }),
      renameChat: (id, title) => set((s) => ({ chats: s.chats.map((c) => (c.id === id ? { ...c, title } : c)) })),
      setDraft: (text) => updateChat((c) => ({ ...c, draft: text })),
      addReference: (given) => {
        const ref = inScene(given);
        updateChat((c) => (c.draftReferences.some((r) => alike(r, ref)) ? c : { ...c, draftReferences: [...c.draftReferences, ref] }));
      },
      removeReference: (refId) => updateChat((c) => ({ ...c, draftReferences: c.draftReferences.filter((r) => r.id !== refId) })),
      setModel: (id) => {
        const model = get().connection?.models.find((m) => m.id === id);
        if (!model) return;
        // Whatever was to be taken later: this is what they want now.
        wanted = null;
        const before = get().connection?.models.find((m) => m.id === get().modelId);
        // An effort the user picked carries over; one that was only the last model's default doesn't.
        const picked = get().effort !== (before?.defaultEffort ?? null) ? get().effort : null;
        const effort = effortFor(model, picked);
        set({ modelId: id, effort });
        saveModel(model, effort);
      },
      setEffort: (effort) => {
        set({ effort });
        const model = get().connection?.models.find((m) => m.id === get().modelId);
        if (model) saveModel(model, effort);
      },
      startPick: () => {
        if (!get().activeChatId) return;
        set((s) => ({ picking: { chatId: s.activeChatId! }, playing: false }));
        useLayout.getState().focusPanel("agent");
      },
      cancelPick: () =>
        set((s) =>
          s.picking ? { picking: null, lastPick: { n: (s.lastPick?.n ?? 0) + 1, chatId: s.picking.chatId, outcome: "cancelled" } } : {},
        ),
      completePick: (target) =>
        set((s) => {
          if (!s.picking) return {};
          const chatId = s.picking.chatId;
          const chat = s.chats.find((c) => c.id === chatId);
          const ref = inScene({ id: uid("ref"), target });
          const duplicate = chat?.draftReferences.some((r) => alike(r, ref)) ?? false;
          return {
            picking: null,
            lastPick: { n: (s.lastPick?.n ?? 0) + 1, chatId, outcome: duplicate ? "duplicate" : "added", target },
            chats: duplicate ? s.chats : s.chats.map((c) => (c.id === chatId ? { ...c, draftReferences: [...c.draftReferences, ref] } : c)),
          };
        }),
      send: async () => {
        const s = get();
        const chat = s.chats.find((c) => c.id === s.activeChatId);
        if (!s.project || !chat || (!chat.draft.trim() && chat.draftReferences.length === 0) || !s.modelId || agentWorking(chat.messages)) return;
        const provider = providerOf(s.modelId);
        // References are frozen at send time so later selection changes can't retarget the request.
        const message = {
          id: uid("msg"),
          role: "user" as const,
          // Removing an @token can leave doubled spaces; keep line breaks.
          text: chat.draft.replace(/[ \t]{2,}/g, " ").trim(),
          at: Date.now(),
          references: structuredClone(chat.draftReferences),
          ...named("scene", sceneName(s.project)),
        };
        // The reply shows working at once, so the turn can be stopped before its first event.
        const reply = agentReply(uid("msg"), Date.now());
        updateChat((c) => ({
          ...c,
          title: c.messages.length === 0 && message.text ? message.text.slice(0, 48) : c.title,
          messages: [...c.messages, message, reply],
          draft: "",
          draftReferences: [],
        }));
        const projectId = s.project.id;
        const inChat = (fn: (messages: ChatMessage[]) => ChatMessage[]) => inRoom(projectId, (chats) => chats.map((c) => (c.id === chat.id ? { ...c, messages: fn(c.messages) } : c)));
        const apply = (e: ProviderEvent) => inChat((ms) => ms.map((m) => (m.id === message.id && !m.delivery ? { ...m, delivery: "sent" as const } : m.id === reply.id ? applyAgentEvent(m, e, provider) : m)));
        const { hear, release } = inPieces((e) => {
          if (e.type === "version.made") return versionMade(projectId, e.name, true);
          apply(e);
          if (e.type !== "turn.done") return;
          if (e.models && e.status === "completed") client.modelsUsed?.(e.models);
          if (!provider) return;
          const signedOut = e.rejected === "signIn" ? true : e.status === "completed" ? false : null;
          const providers = get().agentProviders;
          if (signedOut !== null && signedOut !== providers[provider].signedOut) set({ agentProviders: { ...providers, [provider]: { ...providers[provider], signedOut } } });
          if (e.rejected) {
            // The request comes back as the draft, to send once it's fixed, unless a new one was started.
            inRoom(projectId, (chats) => chats.map((c) => (c.id === chat.id && !c.draft && !c.draftReferences.length ? { ...c, draft: chat.draft, draftReferences: chat.draftReferences } : c)));
          }
        });
        const result = await client.sendAgentMessage(projectId, chat.id, message, { id: s.modelId, ...(s.effort ? { effort: s.effort } : {}) }, hear).finally(release);
        // Set up while this ran: the film's chat couldn't hear of it then, for that starts its host anew.
        for (const p of ["claude", "codex"] as const) if (get().agentProviders[p].connected && get().programs[p]?.installed && allAgents?.installed?.[p] === false) void askAgents(p).then(takeWanted);
        if (result.delivered) return;
        // Not sent: the reply goes, and the reason takes its place.
        inChat((ms) => [
          ...ms.filter((m) => m.id !== reply.id).map((m) => (m.id === message.id ? { ...m, delivery: "not-sent" as const } : m)),
          ...(result.reason ? [{ id: uid("msg"), role: "system" as const, text: result.reason, at: Date.now(), references: [] }] : []),
        ]);
      },
      codexSandbox: null,
      lookAtSandbox: async () => {
        const p = get().project;
        if (!p || !client.codexSandbox || get().codexSandbox) return;
        // Asked once: it is the computer's, not the project's. A failure to look says nothing of it.
        set({ codexSandbox: { state: "none" } });
        const answer = await client.codexSandbox(p.id, false);
        set({ codexSandbox: answer.state === "failed" ? null : answer });
      },
      setUpSandbox: async () => {
        const p = get().project;
        if (!p || !client.codexSandbox || get().codexSandbox?.state === "settingUp") return;
        set({ codexSandbox: { state: "settingUp" } });
        set({ codexSandbox: await client.codexSandbox(p.id, true) });
      },
      answerQuestions: (approvalId, answers) => {
        const chat = selectActiveChat(get());
        const waiting = (q: { id: string; answer?: string }) => q.id === approvalId && !q.answer;
        const turn = chat?.messages.find((m) => m.activity?.status === "working" && m.activity.asks.some(waiting));
        if (!chat || !turn) return;
        client.answerAgent?.(chat.id, approvalId, answers);
        updateChat((c) => ({ ...c, messages: c.messages.map((m) => (m.id === turn.id && m.activity ? { ...m, activity: { ...m.activity, asks: m.activity.asks.map((q) => (waiting(q) ? { ...q, answer: "allowed" as const, chose: answers } : q)) } } : m)) }));
      },
      endForAgent: (taskId) => {
        const chat = selectActiveChat(get());
        if (chat) client.endForAgent?.(chat.id, taskId);
      },
      answerAgent: (approvalId, reply) => {
        const chat = selectActiveChat(get());
        // Ids are the provider session's own and start again with each session: only the running turn's open question.
        const waiting = (q: { id: string; answer?: string }) => q.id === approvalId && !q.answer;
        const turn = chat?.messages.find((m) => m.activity?.status === "working" && m.activity.asks.some(waiting));
        if (!chat || !turn) return;
        client.approveAgent?.(chat.id, approvalId, reply);
        updateChat((c) => ({
          ...c,
          messages: c.messages.map((m) =>
            m.id === turn.id && m.activity ? { ...m, activity: { ...m.activity, asks: m.activity.asks.map((q) => (waiting(q) ? { ...q, answer: ({ once: "allowed", always: "always", no: "declined" } as const)[reply] } : q)) } } : m,
          ),
        }));
      },
      stopAgent: () => {
        const chatId = get().activeChatId;
        if (chatId) client.stopAgent?.(chatId);
      },
    };
  });
  // The app's engine stopped on its own: say so now, not at the next edit, and stop playing.
  client.onEngineExit?.(() => store.setState({ engine: { state: "down" }, playing: false }));
  return store;
}

export const StoreContext = createContext<StoreApi<EditorStore> | null>(null);

export function useEditor<T>(selector: (s: EditorStore) => T): T {
  const store = useContext(StoreContext);
  if (!store) throw new Error("StoreContext missing");
  return useStore(store, selector);
}

export function useEditorApi(): StoreApi<EditorStore> {
  const store = useContext(StoreContext);
  if (!store) throw new Error("StoreContext missing");
  return store;
}

/* Derived selectors shared by features. */
export const selectDuration = (s: EditorState): Frames => (s.project ? sequenceDuration(s.project.sequence) : 0);
export const selectActiveChat = (s: EditorState): Chat | undefined => s.chats.find((c) => c.id === s.activeChatId);
export const selectUsedAssetIds = (s: EditorState): Set<Id> => new Set(s.project ? [...s.project.sequence.clips.map((c) => c.assetId), ...(s.project.sequence.layers ?? []).flatMap((l) => l.shows ?? []), ...(s.project.sequence.scenes ?? []).flatMap((x) => x.uses ?? [])] : []);
