/**
 * The slice of the engine contract this client reads and writes. Times are
 * exact seconds as strings ("3/2"); see time.ts. Fields the client ignores are
 * left out; unknown fields are tolerated.
 */

export type Time = string;

export interface EngineClip {
  id: string;
  /** Media hash. */
  media: string;
  stream: "video" | "audio";
  track: number;
  start: Time;
  source_in: Time;
  duration: Time;
  /** Audio only: level changes and fades, present when set. */
  gains?: EngineGain[];
  fade_in?: Time;
  fade_out?: Time;
  /** Audio only (0.16.0, set_clip_gain): the whole clip's level. */
  gain_db?: number;
  /** Video only (0.14.0): placement over the canvas, present when set. */
  transform?: EngineTransform;
  /** Video only (0.14.0): absent is "stretch". */
  framing?: EngineFraming;
}

/** Canvas pixels from the centre (y down), scale 1 = the framing's size, degrees clockwise, opacity 0..1. */
export interface EngineTransform {
  x?: number;
  y?: number;
  scale?: number;
  rotation?: number;
  opacity?: number;
}

export type EngineFraming = "fit" | "fill" | "stretch";

export type AudioRole = "dialogue" | "voiceover" | "music" | "effects" | "audio";

/** A level change on the clip's own clock (set_gain). */
export interface EngineGain {
  id: string;
  offset: Time;
  duration: Time;
  gain_db: number;
  /** Seconds each ramp takes; absent is a step. */
  ramp?: Time;
}

export interface EngineAudioTrack {
  track: number;
  role: AudioRole;
  muted: boolean;
  solo: boolean;
  /** 0.18.0: the track's fader, when not 0. */
  gain_db?: number;
  /** Present when the track ducks (set_duck). */
  duck?: { by: AudioRole[]; depth_db: number; attack: Time; recovery: Time };
}

export interface EngineTimeline {
  frame_rate: string;
  audio_rate: number;
  clips: EngineClip[];
  audio_tracks?: EngineAudioTrack[];
  /** 0.18.0: the master level, when not 0. */
  master_gain_db?: number;
}

export interface EngineMedia {
  hash: string;
  name: string;
  /** Relative to the workspace root. */
  path: string;
  bytes: number;
  video?: { width: number; height: number; frame_rate: string; frames: number; start: Time; end: Time; codec: string };
  audio?: { sample_rate: number; channels: number; samples: number; start: Time; end: Time; codec: string };
  warnings?: string[];
}

export interface EngineStatus {
  contract: string;
  revision: number;
  head_revision: number;
  state_hash: string;
  state: {
    canvas: { width: number; height: number };
    /** Absent on projects created without a frame rate (stills and motion only). */
    timeline?: EngineTimeline;
  };
  media: EngineMedia[];
  /** Each branch with its undo and redo state (contract 0.12.0). */
  branches: EngineBranch[];
}

export interface EngineBranch {
  name: string;
  tip: number;
  can_undo: boolean;
  can_redo: boolean;
  /** Absent when the edit had no label. */
  undo_label?: string;
  redo_label?: string;
}

export interface EngineCommit {
  revision: number;
  parent: number;
  state_hash: string;
  retried: boolean;
}

export interface EngineUndo {
  revision: number;
  undone_revision: number;
  state_hash: string;
}

/** Engine edit ops this client emits. */
export type EngineOp =
  | { op: "add_clip"; id: string; media: string; stream: "video" | "audio"; track: number; start: Time; source_in: Time; duration: Time }
  | { op: "move_clip"; id: string; delta_frames?: number; track?: number }
  | { op: "trim_clip"; id: string; edge: "start" | "end"; delta_frames?: number; to?: Time }
  | { op: "remove_clip"; id: string }
  | { op: "split_clip"; id: string; frame: number; new_id: string }
  | { op: "set_track"; track: number; muted?: boolean; solo?: boolean; role?: AudioRole; gain_db?: number }
  | { op: "set_master_gain"; gain_db: number };

/** render_range's answer (the parts this client reads). */
export interface EngineRangeRender {
  /** Absolute path of the file written. */
  path: string;
  revision: number;
  format: string;
  width: number;
  height: number;
  frame_rate: Time;
  first_frame: number;
  end_frame: number;
  warnings: string[];
  reuse?: unknown;
  adapter?: unknown;
}
