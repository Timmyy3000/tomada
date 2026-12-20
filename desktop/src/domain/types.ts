/**
 * UI-side view of a Tomada project. The engine owns the real model; these types
 * mirror what a client needs to draw and to address edits. Time on the timeline
 * is an integer frame count at the sequence rate so selection, scrubbing and
 * trimming never drift.
 */

export type Id = string;
export type Frames = number;

export type MediaKind = "video" | "audio" | "image";
export type MediaStatus = "ready" | "analyzing" | "missing" | "failed";

export interface MediaAsset {
  id: Id;
  name: string;
  kind: MediaKind;
  /** Duration in frames at the asset's own rate, rounded to sequence frames. */
  duration: Frames;
  width?: number;
  height?: number;
  hasAudio: boolean;
  /** Playable URL (fixture file or object URL of a user-chosen file). */
  url?: string;
  thumbnailUrl?: string;
  folderId?: Id;
  status: MediaStatus;
  /** Shown when status is failed or missing. */
  statusDetail?: string;
  addedAt: number;
}

export interface MediaFolder {
  id: Id;
  name: string;
}

/** "overlay" is shown as Inset. Roles are labels: they never change the mix or compositing. */
export type TrackRole =
  | "video"
  | "broll"
  | "overlay"
  | "image"
  | "title"
  /* Audio roles are provisional. "audio" is the generic fallback for uncertain media. */
  | "audio"
  | "dialogue"
  | "voiceover"
  | "music"
  | "effects";

export interface Track {
  id: Id;
  /** Stable short reference shown in the header, e.g. "V1", "A1". */
  ref: string;
  role: TrackRole;
  /** The role the track was created with. "Reset to automatic" restores it, whatever the track's position. */
  initialRole: TrackRole;
  hidden: boolean;
  muted: boolean;
  locked: boolean;
  /** Hear only soloed tracks when any track is soloed. A label on the mix, not an effect. */
  soloed: boolean;
  /** Clip-body tint override; null follows the role's default. Never changes rendered media. */
  color: TrackColor | null;
}

/** Named clip tints. The client maps each to a theme-aware swatch. */
export type TrackColor = "teal" | "blue" | "violet" | "green" | "amber" | "rose";

export interface Clip {
  id: Id;
  trackId: Id;
  assetId: Id;
  /** Position on the timeline. */
  start: Frames;
  /** Offset into the source. */
  sourceIn: Frames;
  duration: Frames;
  /** Clips sharing a link group move together (picture + its sound). */
  linkId?: Id;
}

export interface Sequence {
  fps: number;
  /** Top-to-bottom display order. */
  tracks: Track[];
  clips: Clip[];
}

export interface Project {
  id: Id;
  name: string;
  /** Display path of the .toma file. */
  path: string;
  modifiedAt: number;
  media: MediaAsset[];
  folders: MediaFolder[];
  sequence: Sequence;
}

export interface RecentProject {
  id: Id;
  name: string;
  folder: string;
  path: string;
  modifiedAt: number;
  openedAt: number;
  duration: Frames;
  fps: number;
  thumbnailUrl?: string;
  missing: boolean;
}

export type SaveState =
  | { kind: "saved"; at: number }
  | { kind: "saving" }
  | { kind: "unsaved" }
  | { kind: "failed"; message: string; lastSavedAt?: number };

/* Agent */

export type ReferenceTarget =
  | { kind: "clip"; clipId: Id; label: string; trackRef: string; start: Frames; end: Frames }
  | { kind: "track"; trackId: Id; label: string }
  | { kind: "range"; start: Frames; end: Frames; label: string }
  | { kind: "source"; assetId: Id; label: string; sourceIn?: Frames; sourceOut?: Frames };

export interface ContextReference {
  id: Id;
  target: ReferenceTarget;
}

export interface ChatMessage {
  id: Id;
  role: "user" | "agent" | "system";
  text: string;
  at: number;
  /** References frozen at send time. */
  references: ContextReference[];
  /** Delivery state for user messages. */
  delivery?: "sent" | "not-sent";
}

export interface Chat {
  id: Id;
  title: string;
  createdAt: number;
  messages: ChatMessage[];
  draft: string;
  draftReferences: ContextReference[];
}

export interface AgentModel {
  id: string;
  label: string;
  provider: string;
  efforts: string[];
  defaultEffort?: string;
}

export interface AgentConnection {
  /** "demo" = a local catalog for exploring the UI; nothing is sent anywhere. */
  status: "connected" | "disconnected" | "demo";
  providerLabel?: string;
  models: AgentModel[];
}
