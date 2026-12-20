import type { EditOp } from "../domain/edits";
import type { ImportOne } from "./importQueue";
import type { AgentConnection, ChatMessage, Id, MediaAsset, Project, RecentProject, Sequence } from "../domain/types";

export interface ImportResult {
  imported: MediaAsset[];
  rejected: { name: string; reason: string }[];
}

/** A sequence after an edit or history step, with the history state behind the boundary. */
export interface EditResult {
  sequence: Sequence;
  canUndo: boolean;
  canRedo: boolean;
  /** False when the edit changed nothing, so no undo step was recorded. */
  changed?: boolean;
}

/**
 * Things a client may or may not do. Edit ops are named by their type. The UI
 * keeps unsupported ones visible but unavailable, with the client's reason.
 */
export type Capability = EditOp["type"] | "redo" | "importFiles" | "createFromFiles" | "importPaths" | "export";

export interface AgentSendResult {
  delivered: boolean;
  /** Shown to the user when not delivered. */
  reason?: string;
  reply?: ChatMessage;
}

/**
 * The single boundary between the desktop UI and Tomada. The browser build uses
 * the deterministic fixture client; the desktop build will swap in a client
 * that talks to the local app server (same contract the MCP endpoint exposes).
 * UI code must only depend on this interface.
 */
export interface TomadaClient {
  /** "demo" is surfaced in the UI so nobody mistakes fixtures for real work. */
  readonly mode: "demo" | "engine";
  /** Where New project saves by default, as shown to the user and passed back to createProject. */
  readonly defaultFolder: string;

  /** Null when supported; otherwise a short reason shown with the unavailable control. */
  unsupported(cap: Capability): string | null;

  listRecents(): Promise<RecentProject[]>;
  removeRecent(id: Id): Promise<void>;
  restoreRecent(recent: RecentProject): Promise<void>;

  createProject(input: { name: string; folder: string }): Promise<Project>;
  openProject(id: Id): Promise<Project>;
  /** Start a project from dropped or chosen files. */
  createProjectFromFiles(files: File[]): Promise<{ project: Project; result: ImportResult }>;

  importFiles(projectId: Id, files: File[]): Promise<ImportResult>;
  /** Engine mode: import files by native absolute path (from the OS file dialog). */
  importPaths?(projectId: Id, paths: string[]): Promise<ImportResult>;
  /** Desktop app: choose files in the native dialog and import them. Null when cancelled. */
  pickAndImport?(projectId: Id): Promise<ImportResult | null>;
  /**
   * One file's import, for the background queue (`importQueue.ts`): the client
   * runs each of its steps through `step` so the tile shows it and the queue
   * limits concurrency. Throws with a plain-words reason.
   */
  importOne?: ImportOne;
  /** Desktop app: choose files in the native dialog. Empty when cancelled. */
  pickImportPaths?(): Promise<string[]>;
  applyEdit(projectId: Id, op: EditOp): Promise<EditResult>;
  /** History is owned behind the boundary; Ctrl+Z targets the latest edit regardless of author. Null when there's nothing to step to. */
  undo(projectId: Id): Promise<EditResult | null>;
  redo(projectId: Id): Promise<EditResult | null>;
  historyState(projectId: Id): Promise<{ canUndo: boolean; canRedo: boolean }>;

  agentConnection(): Promise<AgentConnection>;
  sendAgentMessage(projectId: Id, chatId: Id, message: ChatMessage, model: { id: string; effort?: string }): Promise<AgentSendResult>;
}
