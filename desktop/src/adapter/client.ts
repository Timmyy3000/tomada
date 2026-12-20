import type { EditOp } from "../domain/edits";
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
  /** What Undo would take back, when the client knows (the engine's edit label). */
  undoLabel?: string;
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
  /**
   * Like `unsupported`, for one specific edit when the answer depends on its target
   * (the engine can only delete the edge tracks). Optional: absent means `unsupported(op.type)` decides.
   */
  unsupportedEdit?(op: EditOp, seq: Sequence): string | null;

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
  applyEdit(projectId: Id, op: EditOp): Promise<EditResult>;
  /** History is owned behind the boundary; Ctrl+Z targets the latest edit regardless of author. Null when there's nothing to step to. */
  undo(projectId: Id): Promise<EditResult | null>;
  redo(projectId: Id): Promise<EditResult | null>;
  historyState(projectId: Id): Promise<Pick<EditResult, "canUndo" | "canRedo" | "undoLabel">>;

  agentConnection(): Promise<AgentConnection>;
  sendAgentMessage(projectId: Id, chatId: Id, message: ChatMessage, model: { id: string; effort?: string }): Promise<AgentSendResult>;
}
