import type { SentFeedback } from "../../domain/sharing";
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
  /** Clips with the same one belong together; one no other clip has was separated on purpose (0.50.0). */
  link?: string;
  /** The group it is in, a path as a layer's (0.52.0, docs/groups.md). */
  group?: string;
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
  /** Video only (group 17 contract preview): the filter stack, first applies first. Absent when empty. */
  effects?: EngineEffect[];
  /** Video only (0.40.0): which part of the picture shows. */
  mask?: unknown;
  /** One lane per animated property (0.31.0); of an audio clip only its gain. Absent when empty. */
  keyframes?: EngineKeyLane[];
  /** Audio only (docs/sounds.md): its media is no file but this sound, made from a recipe. */
  sound?: { name: string; hash: string; params?: Record<string, unknown>; point?: string; start_on?: EngineTie };
  /** Video only (0.48.0, docs/pictures.md): its media is a picture, so it is as long as it is wanted. Its `source_in` is a clock its effects go by, which a trim or split moves (0.49.0) and which may be below 0. The engine sets it. */
  still?: boolean;
  /** How fast it goes through its source, where that isn't as filmed (0.51.0, docs/speed.md): 0 holds a frame, below 0 goes back from `source_in`. */
  speed?: Time;
  /** Where its speed changes on the way, in order of time (0.61.0): `at` seconds after its start it goes over to `to` within `duration`, from the place `from` in its source. `speed` is the one before the first. Absent when empty. */
  ramps?: { at: Time; duration: Time; to: Time; from: Time }[];
  /** Video only (0.50.0): it is drawn with its file's transparency. A clip from before stays without, whatever its file has. */
  clear?: boolean;
}

/** A number in a text that counts, by its keys or standing at `value` (docs/changing-text.md). */
export interface EngineNumber {
  decimals?: number;
  value?: number;
  /** Between thousands; absent: none. After a point, decimals take a comma. */
  separator?: "," | "." | " ";
}

export type EngineEase = "linear" | "ease_in" | "ease_out" | "smooth" | "back" | "spring" | "hold" | "jump" | { cubic_bezier: [number, number, number, number] };
export type EngineKeyValue = number | { x: number; y: number };
/** A layer's can be a colour too: "#rrggbb", in the lanes color, fill and stroke. */
export type EngineLayerKeyValue = EngineKeyValue | string;
/** A lane's property: position is { x, y }; effect names one effect's param; gain is an audio clip's level in dB. Values in the static transform's units. */
export interface EngineLaneRef {
  property: "position" | "scale" | "rotation" | "opacity" | "effect" | "mask" | "gain";
  effect?: string;
  /** "radius" for a blur, else an effect file's own or a mask's. */
  param?: string;
}
/** What a time hangs on (0.62.0, docs/moments.md): `offset` seconds after the moment. */
export interface EngineTie {
  moment: string;
  offset?: Time;
}
/** A graph from a formula, as project_status lists it (docs/plots.md): the ids of its layers that are there. */
export interface EngineGraph {
  /** The scene it is in; absent: in the film. */
  sequence?: string;
  group?: string;
  y?: string;
  /** Where its axes lie now, in canvas pixels; absent when it has no one place. */
  frame?: { x: number; y: number };
  axes?: string;
  curves?: string[];
  points?: string[];
  values?: string[];
  formulas?: string[];
  numbers?: string[];
}
/** A name for a time, with what it follows. */
export interface EngineMoment {
  id: string;
  at: Time;
  follows?: { word: { text: string; clip: string; edge: "start" | "end" } } | { source: { clip: string } } | { cut: { clip: string; edge: "start" | "end" } };
  lost?: boolean;
  waits_for?: string[];
}
export interface EngineKeyLane extends EngineLaneRef {
  /** `at` is seconds on the clip from its first frame. `on`: it hangs on a moment (0.62.0). */
  keys: { at: Time; value: EngineKeyValue; ease: EngineEase; on?: EngineTie }[];
}

/** A blur (docs/effects-keyframes-transitions.md: radius in framed-canvas pixels, 0–100), or an effect file by name (0.39.0, docs/effect-files.md). bypass is left out when false. */
export interface EngineEffect {
  id: string;
  effect: string;
  radius?: number;
  hash?: string;
  params?: Record<string, unknown>;
  bypass?: boolean;
  /** The 3D scene, a layer, whose camera it is given. */
  follow?: string;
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
  /** 0.41.0 (docs/hide-and-lock.md). */
  locked?: boolean;
}

/** 0.41.0: a video track that is hidden or locked; one that is neither isn't listed. */
export interface EngineVideoTrack {
  track: number;
  hidden?: boolean;
  locked?: boolean;
}

export interface EngineTimeline {
  frame_rate: string;
  audio_rate: number;
  clips: EngineClip[];
  audio_tracks?: EngineAudioTrack[];
  video_tracks?: EngineVideoTrack[];
  /** 0.18.0: the master level, when not 0. */
  master_gain_db?: number;
  /** 0.24.0: how long the finished piece should be, in seconds, when set. */
  target_duration?: Time;
  /** Group 17 contract preview: transitions on cuts. Absent when empty. */
  transitions?: EngineTransition[];
  /** 0.35.0: the caption track, absent until something makes one (docs/captions.md). */
  captions?: EngineCaptions;
}

/** A caption style's fields; on a cue, only the ones it overrides. `font` is an imported font's media hash. */
export interface EngineCaptionStyle {
  font?: string;
  weight?: 400 | 500 | 600 | 700;
  size?: number;
  /** Or its middle in canvas pixels (0.72.0). */
  position?: "bottom" | "middle" | "top" | { x: number; y: number };
  background?: "none" | "box";
  /** #rrggbb, and how far the outline reaches past the letters, in pixels (0.50.0). */
  color?: string;
  outline_color?: string;
  outline_width?: number;
  /** How the spoken word shows, and its colour (0.72.0). */
  look?: "none" | "color" | "box" | "pop";
  highlight?: string;
}

/** set_caption_style's fields: null clears one, so the next level shows (0.36.1). */
export type EngineCaptionStylePatch = { [K in keyof EngineCaptionStyle]?: EngineCaptionStyle[K] | null };

/** One cue: exact timeline seconds, start inclusive, end exclusive. */
export interface EngineCue {
  id?: string;
  start: Time;
  end: Time;
  text: string;
  heard?: string;
  style?: EngineCaptionStyle;
  /** The group it is in, as a clip's (0.52.0). */
  group?: string;
  /** When each word is spoken, in seconds from the start (0.72.0). */
  words?: Time[];
}

export interface EngineCaptions {
  cues: EngineCue[];
  style?: EngineCaptionStyle;
  hidden?: boolean;
  locked?: boolean;
  /** The audio track transcribed and the engine's stamp of what it played then. */
  source?: { track: number; stamp: string };
}

/** A dissolve over `cut − before … cut + after`, the cut being where `to` starts. */
export interface EngineTransition {
  id: string;
  transition: "dissolve";
  from: string;
  to: string;
  before: Time;
  after: Time;
}

export interface EngineMedia {
  hash: string;
  name: string;
  /** Relative to the workspace root. */
  path: string;
  bytes: number;
  video?: { width: number; height: number; frame_rate: string; frames: number; start: Time; end: Time; codec: string; /** A picture (0.48.0). `clear`: some of it is transparent. */ still?: { clear: boolean; turned: number } };
  audio?: { sample_rate: number; channels: number; samples: number; start: Time; end: Time; codec: string };
  warnings?: string[];
}

/** What is sent to us and whether it may be (0.69.0, docs/telemetry.md). */
export interface EngineTelemetry {
  usage: boolean;
  feedback: boolean;
  /** Off whatever the two say: a variable on this computer, or a development build. */
  forced_off: "environment" | "development" | null;
  notice_shown: boolean;
  feedback_sent: number;
  sent_file: string;
  /** Feedback, the newest first, when it was asked for. */
  recent?: { at: string; status: "sent" | "waits" | "refused"; message: { kind: SentFeedback["kind"]; text: string } }[];
}

export interface EngineStatus {
  contract: string;
  revision: number;
  head_revision: number;
  state_hash: string;
  state: {
    /** 0.24.0: the display name, when one is set. */
    name?: string;
    canvas: { width: number; height: number };
    /** Text and graphics. */
    layers?: { id: string }[];
    /** What is set on groups of them (0.44.0); a layer names its group by path. */
    layer_groups?: EngineLayerGroup[];
    moments?: EngineMoment[];
    /** The scenes of the film with all that is in them (0.103.0, docs/film-scenes.md), in the order they were made. */
    sequences?: EngineSequence[];
    /** Absent on projects created without a frame rate (stills and motion only). */
    timeline?: EngineTimeline;
  };
  media: EngineMedia[];
  /** The graphs that are there, worked out as they are asked for. Absent from an older engine. */
  graphs?: EngineGraph[];
  /** Every scene of the film by what names its content, also those that weren't asked for (`scenes` of the call) and so aren't in `state`. */
  scenes?: { id: string; name: string; hash: string }[];
  /** Each branch with its undo and redo state (contract 0.12.0). */
  branches: EngineBranch[];
}

/** What another project would be as a scene of this one (project_fits). */
export interface EngineFit {
  /** Absent, with the rates: it is a still picture. */
  duration?: Time;
  width: number;
  height: number;
  frame_rate?: string;
  audio_rate?: number;
  layers: number;
  clips: number;
  sounds: number;
  /** The level of its whole mix. Absent: 0. */
  master_gain_db?: number;
  target_duration?: Time;
  /** Names of its effects that wait for the person's word on this computer. */
  effects_not_allowed?: string[];
  /** Names of the files it plays that can't be read from here. */
  missing: string[];
  /** What of it would have to be copied into the film's folder. */
  copies?: { hash: string; name: string; path: string; bytes: number; elsewhere: boolean; network: boolean; allowed: boolean }[];
  /** Bytes the film's drive has room for. Absent: not known. */
  room?: number;
  /** Why it can't be a scene, for an agent. Absent: it can. */
  why?: string;
}

/** footage_copy: what it copied and linked, and the projects it left out. */
export interface EngineFootage {
  copied: (EngineMedia & { bytes: number })[];
  left?: { file: string; name?: string; why: string }[];
  /** With `undo`: the hashes of what was taken back. */
  taken_back?: string[];
}

/** A scene of the film: what a state has, without what belongs to the film (its size, rates and master level). */
export interface EngineSequence {
  id: string;
  name: string;
  layers?: { id: string }[];
  clips?: EngineClip[];
  audio_tracks?: EngineAudioTrack[];
  video_tracks?: EngineVideoTrack[];
  transitions?: EngineTransition[];
  captions?: EngineCaptions;
  layer_groups?: EngineLayerGroup[];
  moments?: EngineMoment[];
}

export interface EngineLayerGroup {
  group: string;
  hidden?: boolean;
  locked?: boolean;
  /** Canvas pixels from the middle of the canvas. */
  anchor?: { x: number; y: number };
  /** The point of a clip it sticks to (0.70.0): its position keys were measured from that. */
  follow?: { clip?: string; /** Or of a 3D scene (0.100.0): it goes with the camera of that. */ scene?: string } | null;
  /** `at` in timeline seconds. */
  keyframes?: { property: "position" | "scale" | "rotation" | "opacity"; keys: { at: Time; value: EngineKeyValue; ease?: EngineEase; on?: EngineTie }[] }[];
}

export interface EngineBranch {
  name: string;
  tip: number;
  can_undo: boolean;
  can_redo: boolean;
  /** Absent when the edit had no label. */
  undo_label?: string;
  redo_label?: string;
  /** The revision it began from. */
  origin?: number;
  /** What a person calls it. Absent: nobody has given it one. */
  title?: string | null;
  /** Its newest step, and when it was made and by whom. */
  changed?: { at?: string; author?: string; label?: string };
  created?: { at?: string; author?: string };
}

export interface EngineCommit {
  revision: number;
  parent: number;
  state_hash: string;
  retried: boolean;
  /** What the edit changed beyond what was asked (a level change or fade a trim shortened). Absent when nothing. */
  notes?: string[];
}

export interface EngineUndo {
  revision: number;
  undone_revision: number;
  state_hash: string;
}

/** media_peaks (0.26): a file's sound as peak levels, 1000 a second, mono, 0..32767. */
export interface EnginePeaks {
  has_audio: boolean;
  note?: string;
  /** Source time of the first level: a clip's source_in counts from the file's zero, the levels from here. */
  source_start?: Time;
  bins_per_second: number;
  /** Of the whole sound, also when fewer levels came. */
  duration_s?: number;
  /** 16-bit little-endian signed levels, base64. */
  peaks?: string;
}

export interface EngineRedo {
  revision: number;
  /** The edit made again. */
  redone_revision: number;
  /** All of them, the oldest first, where one undo had taken back several: as many new steps, and `revision` is the last. */
  redone?: { revision: number; label?: string }[];
  state_hash: string;
}

/** Engine edit ops this client emits. */
export type EngineOp =
  /** `sound`: with the sound of the same file or scene, as a second clip linked to it. */
  | { op: "add_clip"; id: string; media: string; stream: "video" | "audio"; track: number; start: Time; source_in: Time; duration: Time; sound?: true }
  /** Scenes of the film (0.103.0): made or named, removed, and room made in the film or closed. */
  | { op: "set_sequence"; id: string; name?: string }
  /** Out of what is in the film, which `clip` then shows in its place, or the film of another project. */
  | { op: "set_sequence"; id: string; name: string; clip: string; clips: string[]; layers?: string[]; cues?: string[] }
  | { op: "set_sequence"; id: string; name: string; clip: string; group: string }
  | { op: "set_sequence"; id: string; name: string; file: string }
  /** `apart`: what is in it stays, in the film, as a group. */
  | { op: "remove_sequence"; id: string; apart?: true }
  | { op: "shift_from"; at: Time; by: Time }
  | { op: "move_clip"; id: string; delta_frames?: number; track?: number; alone?: true }
  | { op: "trim_clip"; id: string; edge: "start" | "end"; delta_frames?: number; to?: Time; alone?: true }
  | { op: "remove_clip"; id: string; alone?: true }
  /** Clips belong together, or each goes by itself (0.50.0, docs/linked-clips.md). Without `alone`, what is done to one is done to both. */
  | { op: "link_clips"; clips: string[]; linked?: false }
  /** Another speed for a clip and those it is linked with; at 0 the frame at `at` is held (0.51.0, docs/speed.md). */
  | { op: "set_speed"; clip: string; speed: Time; at?: Time; duration?: Time; sound?: "on" | "pause"; push?: true; pitch?: "follow" }
  | { op: "add_effect"; clip: string; effect: string; radius: number; id?: string; index?: number }
  | { op: "update_effect"; clip: string; id: string; radius?: number; bypass?: boolean; index?: number }
  | { op: "remove_effect"; clip: string; id: string }
  | { op: "add_transition"; transition: "dissolve"; from: string; to: string; before: Time; after: Time; id?: string }
  | { op: "update_transition"; id: string; before?: Time; after?: Time }
  | { op: "remove_transition"; id: string }
  | { op: "set_transform"; clip: string; x?: number; y?: number; scale?: number; rotation?: number; opacity?: number }
  | ({ op: "set_keyframe"; clip: string; at: Time; value?: EngineKeyValue; ease?: EngineEase } & EngineLaneRef)
  | ({ op: "move_keyframe"; clip: string; from: Time; to: Time } & EngineLaneRef)
  | ({ op: "remove_keyframe"; clip: string; at: Time } & EngineLaneRef)
  | ({ op: "clear_keyframes"; clip: string } & EngineLaneRef)
  | { op: "split_clip"; id: string; frame: number; new_id: string; alone?: true }
  | { op: "set_track"; track: number; muted?: boolean; solo?: boolean; role?: AudioRole; gain_db?: number; locked?: boolean }
  | { op: "set_track"; stream: "video"; track: number; hidden?: boolean; locked?: boolean }
  | { op: "set_master_gain"; gain_db: number }
  | { op: "set_clip_gain"; clip: string; gain_db: number }
  | { op: "set_gain"; clip: string; id: string; offset: Time; duration: Time; gain_db: number; ramp: Time }
  | { op: "update_text"; id: string; text?: string; number?: EngineNumber; word_times?: Time[]; size_px?: number; tracking_px?: number; color?: string; x?: number; y?: number; opacity?: number }
  | { op: "update_vector"; id: string; x?: number; y?: number; scale?: number; opacity?: number }
  /** Laid over what the scene is: what it doesn't name stays, and null takes away. */
  | { op: "set_scene"; layer: string; scene: { parts: Record<string, { color?: string; video?: { media: string; from?: null }; materials?: Record<string, { color: string }> }> } }
  /** Only one that follows nothing is put at a time by hand. */
  | { op: "set_moment"; id: string; at: Time }
  | { op: "set_layer"; layer: string; follow?: null; start?: Time; duration?: Time | null; hidden?: boolean; locked?: boolean; blend?: "normal" | "add" | "screen" | "multiply" }
  | { op: "set_group"; group: string; follow?: null; hidden?: boolean; locked?: boolean; keyframes?: { property: string; keys: { at: Time; value: EngineKeyValue; ease?: EngineEase; on?: EngineTie }[] }[] }
  | { op: "move_group"; group: string; dx?: number; dy?: number; delta_frames?: number }
  | { op: "trim_group"; group: string; edge: "start" | "end"; to: Time }
  | { op: "remove_group"; group: string }
  /** Puts these in a group, out of the one they were in; null only takes them out (0.52.0, docs/groups.md). */
  | { op: "group_range"; group: string | null; clips?: string[]; cues?: string[]; layers?: string[] }
  /** Null takes it apart: what was in it stays where it is. */
  | { op: "rename_group"; group: string; to: string | null }
  | { op: "remove_layer"; id: string }
  | { op: "set_motion"; layer: string; motion: object | null }
  | { op: "set_keyframes"; layer: string; property: string; part?: string; effect?: string; param?: string; keys: { at: Time; value: EngineLayerKeyValue; ease?: EngineEase; on?: EngineTie }[] }
  | { op: "clear_keyframes"; layer: string; property: "scale" | "rotation" | "opacity" }
  | { op: "set_project_name"; name?: string }
  | { op: "set_canvas"; width: number; height: number }
  | { op: "move_track"; stream: "video" | "audio"; from: number; to: number }
  | { op: "set_timeline_rates"; frame_rate?: Time; audio_rate?: number }
  | { op: "set_target_duration"; duration?: Time }
  | { op: "set_captions"; captions: EngineCaptions | null }
  | { op: "update_cue"; id: string; start?: Time; end?: Time; text?: string }
  | { op: "remove_cue"; id: string }
  | ({ op: "set_caption_style"; cue?: string; reset?: true } & EngineCaptionStylePatch)
  | { op: "set_caption_track"; hidden?: boolean; locked?: boolean };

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
  /** With `fast` (0.84.0): whether the graphics card encoded it. */
  fast?: boolean;
  reuse?: unknown;
  adapter?: unknown;
}

/** project_export's answer (0.37.0). */
export interface EngineProjectExport {
  /** Absolute paths of the new folder and of the project file in it. */
  path: string;
  project: string;
  revision: number;
  /** How many originals were copied. */
  media: number;
  bytes: number;
  /** Media no branch uses at its tip and whose original is missing or changed. */
  left_out: { hash: string; name: string; reason: string }[];
}

/* Live refresh (contract 0.17.0): project_watch notifications and timeline_diff. */

/** notifications/tomada/revision: the watched branch's tip moved, whoever committed. */
export interface RevisionNotice {
  project: string;
  branch: string;
  revision: number;
  state_hash: string;
  /** The tip this watch last reported. */
  previous_revision: number;
  can_undo: boolean;
  can_redo: boolean;
  undo_label?: string;
  redo_label?: string;
  /** The committing MCP client's name, when recorded. */
  author?: string;
  /** Committed through this server: this app's own edit, already applied. */
  own: boolean;
  /** Another film has been put in the file's place: nothing known of the last one holds for it. */
  replaced?: boolean;
}

/** notifications/tomada/branches: a branch was made, got another title or moved, whichever one is watched. */
export interface BranchNotice {
  project: string;
  name: string;
  title?: string | null;
  tip: number;
  origin?: number;
  /** Who made its newest step: nobody's yet where the branch was only made. */
  author?: string;
  changed?: EngineBranch["changed"];
  created?: EngineBranch["created"];
  own: boolean;
}

/** notifications/tomada/media: files linked or relinked (an import makes no revision). */
export interface MediaNotice {
  project: string;
  added: EngineMedia[];
  removed: string[];
}

/** notifications/tomada/watch_ended: the file can no longer be read and the watch is gone. */
export interface WatchEnded {
  project: string;
  reason: string;
}

/** timeline_diff: what differs between two revisions. */
export interface TimelineDiff {
  from: number;
  to: number;
  state_hash: string;
  /** `from` isn't in the file: read project_status instead. */
  reset?: boolean;
  clips: { added: EngineClip[]; changed: EngineClip[]; removed: string[] };
  audio_tracks: { changed: EngineAudioTrack[]; removed: number[] };
  tracks: { video_top?: number; audio_top?: number };
  /** Other parts that differ (canvas, background, layers, timeline): read project_status again. */
  sections: string[];
  /** Scenes that were made, removed or changed (0.103.0): read again too. */
  sequences?: string[];
}
