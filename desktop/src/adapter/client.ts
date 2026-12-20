import type { EditOp } from "../domain/edits";
import type { AgentConnection, ChatMessage, Id, MediaAsset, Project, RecentProject, Sequence } from "../domain/types";

export interface ImportResult {
  imported: MediaAsset[];
  rejected: { name: string; reason: string }[];
}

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

  listRecents(): Promise<RecentProject[]>;
  removeRecent(id: Id): Promise<void>;
  restoreRecent(recent: RecentProject): Promise<void>;

  createProject(input: { name: string; folder: string }): Promise<Project>;
  openProject(id: Id): Promise<Project>;
  /** Start a project from dropped or chosen files. */
  createProjectFromFiles(files: File[]): Promise<{ project: Project; result: ImportResult }>;

  importFiles(projectId: Id, files: File[]): Promise<ImportResult>;
  applyEdit(projectId: Id, op: EditOp): Promise<Sequence>;
  /** History is owned behind the boundary; Ctrl+Z targets the latest edit regardless of author. */
  undo(projectId: Id): Promise<Sequence | null>;
  redo(projectId: Id): Promise<Sequence | null>;

  agentConnection(): Promise<AgentConnection>;
  sendAgentMessage(projectId: Id, chatId: Id, message: ChatMessage, model: { id: string; effort?: string }): Promise<AgentSendResult>;
}
