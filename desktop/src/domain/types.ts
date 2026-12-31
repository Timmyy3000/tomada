import type { Answers, Question } from "../../agent-host/events";
import type { Layer, LayerGroup } from "./layers";
import type { Hangs, Moment } from "./moments";
import type { ClipLevels, TrackDuck } from "./mix";
/**
 * UI-side view of a Tomada project. The engine owns the real model; these types
 * mirror what a client needs to draw and to address edits. Time on the timeline
 * is an integer frame count at the sequence rate so selection, scrubbing and
 * trimming never drift.
 */

export type Id = string;
export type Frames = number;

export type MediaKind = "video" | "audio" | "image";
/** noPreview: outside the workspace folder. The app's engines can edit with it but neither preview nor export reads it. */
export type MediaStatus = "ready" | "analyzing" | "missing" | "failed" | "noPreview";

/** Stream codecs as ffprobe names them ("h264", "hevc", "aac", "eac3"), where known. */
export interface Codecs {
  video?: string;
  audio?: string;
}

export interface MediaAsset {
  id: Id;
  name: string;
  kind: MediaKind;
  /** Duration in frames at the asset's own rate, rounded to sequence frames. An image has none: this is how long a new clip of it is. */
  duration: Frames;
  width?: number;
  height?: number;
  hasAudio: boolean;
  /** An image some of which is transparent: what is under it shows there. */
  clear?: true;
  /** Known only when the container or the engine names them. */
  codecs?: Codecs;
  /** Playable URL (fixture file or object URL of a user-chosen file). */
  url?: string;
  thumbnailUrl?: string;
  folderId?: Id;
  status: MediaStatus;
  /** Shown when status is failed, missing or noPreview. */
  statusDetail?: string;
  /** Outside the workspace folder: it may preview (the host allowed the file), but export can't read it yet. */
  outside?: true;
  /** Outside the project's folder and not allowed by the user, so nothing has looked at it. `refused`: they said no. */
  asks?: { path: string; network: boolean; refused: boolean };
  /** Allowed, and its disk or server hasn't said yet whether it is there. */
  looking?: true;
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
  /** Engine only: an older client stored a solo here. Shown as stale, never applied (0.17+ mixes ignore it). */
  storedSolo?: true;
  /** Clip-body tint override; null follows the role's default. Never changes rendered media. */
  color: TrackColor | null;
  /** Engine only: this track goes down under clips on tracks with these roles. See domain/mix.ts. */
  duck?: TrackDuck;
  /** The track's fader in dB (engine 0.18 set_track gain_db). Absent is 0: the clips as they are. */
  gainDb?: number;
}

/** Named clip tints. The client maps each to a theme-aware swatch. */
export type TrackColor = "teal" | "blue" | "violet" | "green" | "amber" | "rose";

/**
 * A change of speed on the way (docs/speed.md, "Speed ramps"), in frames: `at` frames after the clip's start it begins to go
 * over to `to`, and is there `duration` frames later. `from` is the place in the file where that begins. After a cut a part
 * keeps those outside it too, so `at` can lie before its start or behind its end. None is a whole number for sure.
 */
export interface Ramp {
  at: number;
  duration: number;
  to: number;
  from: number;
}

/** A sound the engine makes (docs/sounds.md of the engine). */
export interface Made {
  /** It as a file would be, called after the sound; `url` stands for its levels only, nothing plays it. */
  asset: MediaAsset;
  fps: number;
  /** What it is set to, in words. */
  params: { name: string; value: string }[];
  /** The moment its start hangs on. */
  startsOn?: Id;
}

export interface Clip {
  id: Id;
  trackId: Id;
  assetId: Id;
  /** Engine only: no file, its sound is made from a recipe. Ask assetOf (domain/clips.ts) for what it plays. */
  made?: Made;
  /** No file, it shows a scene of the film (domain/scenes.ts), or is its sound. `asset` stands for the file: ask assetOf. */
  scene?: { id: Id; asset?: MediaAsset };
  /** Position on the timeline. */
  start: Frames;
  /** Offset into the source. */
  sourceIn: Frames;
  duration: Frames;
  /** Of an image: the same at every time, so it has no end of its own and `sourceIn` stays 0. */
  still?: true;
  /** How fast it goes through its file, where that isn't as filmed: 0 holds one frame, below 0 goes back from `sourceIn` (domain/speed.ts). */
  speed?: number;
  /** Where its speed changes on the way, in order of time. `speed` is the one before the first. Absent when there is none. */
  ramps?: Ramp[];
  /** The group of the project it is in, as a layer's: names from the outermost in, with a slash between (domain/parts.ts). */
  group?: string;
  /** Clips sharing a link group move together (picture + its sound). */
  linkId?: Id;
  /*
   * Properties below are absent until set; read them through domain/properties.ts,
   * which supplies defaults. In engine mode, transform, effects and keyframes are
   * read from the engine and changed through `value` and the key ops (0.31.0);
   * the engine has no per-clip ducking (see the desktop README).
   */
  transform?: Partial<Transform>;
  /** How the picture is sized to the frame before the transform. Absent: stretch, as in the engine. */
  framing?: Framing;
  sound?: Partial<ClipSound>;
  /** Engine only: level changes, fades and clip gain in seconds, as the engine mixes them. Overrides `sound` in the mix. */
  levels?: ClipLevels;
  /** Engine only: what is under it can show through its picture (a mask, an effect file, a video's transparency). */
  seeThrough?: true;
  /** Engine only: a video drawn with its file's transparency. Another clip of the same file may not be. */
  clear?: true;
  /** Present on text clips, which have no media asset (assetId is ""). */
  text?: TextStyle;
  /** Animated properties, one track each, shaped as docs/effects-keyframes-transitions.md has them. */
  keyframes?: KeyTrack[];
  /** Its keys that hang on a moment, of any property, also those without controls here. `at` is clip time. */
  tied?: Hangs[];
  /** Filters on the picture, in the order they apply (group 17). Absent: none. */
  effects?: Effect[];
}

/**
 * A filter on a clip (17A/B), as docs/effects-keyframes-transitions.md shapes it. Only Blur is worked
 * out; its id is stable for its life and unique within the clip, so Properties, keyframes and the agent
 * can name it. Applied after framing, before the transform.
 */
export interface Effect {
  id: Id;
  /** "blur", or the name of an effect file (docs/effect-files.md), which only the engine draws. */
  effect: string;
  /** Blur radius in canvas pixels at the framed size (transform scale 1), 0–100. 0 for any other effect. */
  radius: number;
  /** Off in preview and export, kept in the stack (the eye in Properties). */
  bypass?: true;
}

/** Position is the clip centre's offset from the frame centre, in frame pixels. Scale and opacity are percentages. */
export interface Transform {
  x: number;
  y: number;
  scale: number;
  rotation: number;
  opacity: number;
}

export type Framing = "fit" | "fill" | "stretch";

export interface ClipSound {
  volumeDb: number;
  fadeIn: Frames;
  fadeOut: Frames;
  /** "Lower music during this clip". */
  duck: { on: boolean; depthDb: number };
}

export type TextWeight = "Regular" | "Medium" | "Semibold" | "Bold";
export type TextAlign = "left" | "center" | "right";

export interface TextStyle {
  words: string;
  font: string;
  weight: TextWeight;
  size: number;
  align: TextAlign;
  /** #RRGGBB */
  color: string;
  background: boolean;
}

export type AnimatedProp = "x" | "y" | "scale" | "rotation" | "opacity" | "volume" | "size";
/**
 * Incoming easing, named as the contract names it: how the value travels from the previous key to this one. `hold` stays
 * at the previous one until this key; `jump`, what a hold becomes in a clip turned backwards, is at this one from there on.
 */
export type Ease = "linear" | "ease_in" | "ease_out" | "smooth" | "back" | "spring" | "hold" | "jump" | { cubic_bezier: [number, number, number, number] };
export interface Point {
  x: number;
  y: number;
}
/** A property keys hold a number for. Volume and size are demo-only (the contract has neither). */
export type NumberProperty = "scale" | "rotation" | "opacity" | "volume" | "size";
/**
 * What keys animate, in the contract's tagged form: a transform property (position is one {x, y} property),
 * or an effect's parameter as `{ property: "effect", effect: <id>, param: "radius" }`.
 */
export type KeyTarget = { property: "position" } | { property: NumberProperty } | { property: "effect"; effect: Id; param: "radius" };
export type KeyValue = number | Point;

export interface Keyframe<V extends KeyValue = number> {
  /** Clip time: frames from the clip's start (the adapter writes seconds, as for every time). May lie outside the clip. */
  at: Frames;
  /** In the app's units for the property's static form (scale and opacity in %, position in frame pixels). */
  value: V;
  /** Incoming easing; the first key's is kept and unused. */
  ease: Ease;
}

/** One animated property and its keys, in time order. */
export type KeyTrack =
  | { property: "position"; keys: Keyframe<Point>[] }
  | { property: NumberProperty; keys: Keyframe[] }
  | { property: "effect"; effect: Id; param: "radius"; keys: Keyframe[] };

/** Project frame. Demo-only fields where the engine differs: its backdrop is an image, not a colour. */
export interface FrameSettings {
  width: number;
  height: number;
  /** #RRGGBB */
  backdrop: string;
}

/** A scene of a film, as the film knows it: a timeline of its own, shown by a clip. Never a 3D scene, which is a layer. */
export interface FilmScene {
  id: Id;
  name: string;
  /** How long it is inside. 0: nothing is in it yet. */
  runs: Frames;
  /** How much is in it: texts and graphics, pictures and videos, sounds. */
  layers: number;
  clips: number;
  sounds: number;
  /** The files it uses. */
  uses?: Id[];
  /** A picture of it, where one is there from the start. */
  picture?: string;
  /** Names what is in it: another one after every change. A picture of it is asked for by this. */
  stamp?: string;
  /** Where in it something is, as stretches of its time: texts, graphics, pictures and videos, sounds. Absent until it is known. */
  inside?: [Frames, Frames][][];
}

export interface Sequence {
  fps: number;
  /** The frame rate exactly, as the engine writes it ("30", "30000/1001"). Absent: `fps` is exact. */
  rate?: string;
  /** Sound samples per second. Absent is 48000. */
  audioRate?: number;
  /** How long the finished piece should be, in seconds: a goal, never a trim (engine 0.24 set_target_duration). */
  target?: number;
  /** The project's display name, when one is set (engine 0.24 set_project_name); else the file's name shows. */
  title?: string;
  frame: FrameSettings;
  /** Top-to-bottom display order. */
  tracks: Track[];
  clips: Clip[];
  /** Engine only: where the last text or graphics layer with a duration of its own ends. Layers aren't clips here. */
  graphicsEnd?: Frames;
  /** Engine only: where the film ends though a sound goes on for a part of the next frame: that makes no frame. */
  pictureEnd?: Frames;
  /** Engine only: text and graphics, in drawing order, lowest first (domain/layers.ts). Absent when there are none. */
  layers?: Layer[];
  /** Engine only: what is set on groups of them as a whole. A group with nothing set is only its layers' `group`. */
  layerGroups?: LayerGroup[];
  /** Engine only: names for times, in order of time (domain/moments.ts). Absent when there are none. */
  moments?: Moment[];
  /** The master fader in dB, on the sum of the heard tracks (engine 0.18 set_master_gain). Absent is 0. */
  masterGainDb?: number;
  /** Transitions on cuts (group 17). Absent when there are none. See domain/transitions.ts. */
  transitions?: Transition[];
  /** The CC track (group 18): one per sequence, above the picture tracks. Absent until captions are made. */
  captions?: CaptionTrack;
  /** The film's scenes, in no order (scenesIn has them as they are seen). Absent when there are none, and in a scene. */
  scenes?: FilmScene[];
}

/** How the word that is spoken shows: as all others, in a colour, on a box, or each word coming as it is spoken. */
export type CaptionLook = "none" | "color" | "box" | "pop";

/** How captions look; the track's style, and a cue's overrides of it (18F). Sizes in project pixels. */
export interface CaptionStyle {
  font: string;
  weight: 400 | 500 | 600 | 700;
  size: number;
  /** A point is the caption's middle in the frame, kept away from its edges (domain/captions.ts). */
  position: "bottom" | "middle" | "top" | Point;
  /** None draws the text with a shadow; Box puts it on a contrast backing. */
  background: "none" | "box";
  /** #rrggbb, as is the outline's. */
  color: string;
  outlineColor: string;
  /** How far the outline reaches out from the letters; 0 is none. */
  outline: number;
  /** Absent is none. */
  look?: CaptionLook;
  /** #rrggbb: the spoken word, or the box behind it. Absent: see litOf. */
  highlight?: string;
}

/** One caption: start inclusive, end exclusive, in project frames. */
export interface Cue {
  id: Id;
  start: Frames;
  end: Frames;
  text: string;
  /** What recognition heard, kept apart from corrections. Absent for imported or typed cues. */
  heard?: string;
  /** This caption's own style, over the track's. Absent: the track's. */
  style?: Partial<CaptionStyle>;
  /** The group of the project it is in, as a clip's. */
  group?: string;
  /** The frame each of its words is spoken from, counted from its start: as it was heard, or a guess by their length. */
  words?: Frames[];
}

export interface CaptionTrack {
  id: Id;
  /** In time order, never overlapping. */
  cues: Cue[];
  style: CaptionStyle;
  hidden?: boolean;
  locked?: boolean;
  /** The audio track transcribed, and what it was when transcribed, to tell when it changes (18H). */
  source?: { trackId: Id; stamp: string };
}

/** A dissolve on the cut from `from` to `to`, with independent sides in frames (17C/D/I). */
export interface Transition {
  id: Id;
  transition: "dissolve";
  from: Id;
  to: Id;
  /** Frames before the cut. */
  before: Frames;
  /** Frames after the cut. */
  after: Frames;
}

export interface Project {
  id: Id;
  name: string;
  /** Display path of the .toma file. */
  path: string;
  modifiedAt: number;
  media: MediaAsset[];
  folders: MediaFolder[];
  /** What is open: the film, or one of its scenes, as `id` says (domain/versions.ts). */
  sequence: Sequence;
  /** While a scene is open: the film it is in. */
  film?: Sequence;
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
  /**
   * Why there is no picture of it as it is now: one is `wanted` and can be asked for (lookAtRecent), nothing is in it, it
   * can't be read, a newer Tomada saved it, or no frame could be shown.
   */
  card?: "wanted" | "empty" | "unreadable" | "newer" | "none";
}

export type SaveState =
  | { kind: "saved"; at: number }
  | { kind: "saving" }
  | { kind: "unsaved" }
  | { kind: "failed"; message: string; lastSavedAt?: number };

/* Agent */

export type ReferenceTarget =
  | { kind: "clip"; clipId: Id; label: string; trackRef: string; start: Frames; end: Frames }
  /** Text and graphics: a group, a word or a graphic, by every layer in it. */
  | { kind: "layers"; label: string; start: Frames; end: Frames; layers: { id: Id; words?: string; start: Frames; end: Frames }[] }
  /** One caption, or without an id all of them. */
  | { kind: "captions"; cueId?: Id; label: string; start: Frames; end: Frames }
  | { kind: "track"; trackId: Id; label: string }
  | { kind: "range"; start: Frames; end: Frames; label: string }
  | { kind: "source"; assetId: Id; label: string; sourceIn?: Frames; sourceOut?: Frames };

/** A scene by its id, and what it is called: its number changes with its place, so it is never handed on. */
export interface SceneName {
  id: Id;
  name: string;
}

export interface ContextReference {
  id: Id;
  target: ReferenceTarget;
  /** The scene it was pointed at in: its ids and times are of that one. Absent in the film. */
  scene?: SceneName;
  /** The scene that the clip pointed at shows. */
  shows?: SceneName;
}

export interface ChatMessage {
  id: Id;
  role: "user" | "agent" | "system";
  text: string;
  at: number;
  /** References frozen at send time. */
  references: ContextReference[];
  /** The scene that was open when it was sent. */
  scene?: SceneName;
  /** Delivery state for user messages. */
  delivery?: "sent" | "not-sent";
  /** An agent turn: what it did and how it ended. Its text streams into `text`. */
  activity?: AgentActivity;
  /** Nobody asked for this turn: something the agent left running ended, and it went on with that. */
  own?: true;
}

/** One agent turn as the panel shows it, built only from the provider's real events. */
export interface AgentActivity {
  status: "working" | "done" | "failed" | "stopped";
  steps: AgentStep[];
  /** Questions the agent asked before acting, with the user's answer once given. */
  asks: AgentAsk[];
  /** Edits that landed on the timeline in this turn. */
  edits: number;
  /** Which steps of the project's history those were, as far as the tools said. */
  landed?: number[];
  error?: string;
  /** The provider refused the person: they aren't signed in, or their plan doesn't include it. The setup puts it right. */
  refused?: { by: "claude" | "codex"; why: "signIn" | "plan" };
}

export interface AgentStep {
  id: string;
  /** The tool as the provider names it, e.g. edit_apply or Read. */
  tool: string;
  server?: string;
  /** What this call of the tool is for, where the tool alone doesn't say: only a list of what would go, or stretches taken out of the film. */
  does?: "list" | "take_out";
  /** What it does it with: the command, the address, the words it looks for, the file. */
  what?: string;
  /** What came out of it. */
  output?: string;
  state: "running" | "done" | "failed";
  /** It failed only because the user said no, or stopped it. */
  why?: "declined" | "stopped";
  /** How far it is while it runs, where the engine says so. */
  at?: { percent: number; stage: string };
  error?: string;
}

export interface AgentAsk {
  id: string;
  title: string;
  detail?: string;
  /** What the agent says it is for, in its own words. */
  says?: { by: "Claude" | "Codex"; words: string };
  /** The agent's program can stop asking for this: always, or for this chat, and what "this" is. */
  more?: { for: "always" | "chat"; what: string };
  /** Not about a step: whether to use what the project's folder brings for the agent. */
  folder?: true;
  /** It asks with choices (agent-host/events.ts); `chose` is what the user answered. */
  questions?: Question[];
  chose?: Answers;
  answer?: "allowed" | "always" | "declined";
}

export interface Chat {
  id: Id;
  title: string;
  createdAt: number;
  messages: ChatMessage[];
  draft: string;
  draftReferences: ContextReference[];
  /** What the agent left running, and that still runs. */
  running?: { id: string; what: string }[];
}

export interface AgentModel {
  id: string;
  label: string;
  provider: string;
  /** The exact model behind the label, as its provider names it: "claude-opus-5-6" for "Claude Opus 5.6". */
  detail?: string;
  /** Effort levels as the provider names them; none when the model has no effort. */
  efforts: string[];
  /** What it runs at when none is chosen, where the provider says. */
  defaultEffort?: string;
  /** The provider's own default. */
  isDefault?: true;
  /** It runs on a key or gateway of the person's own, not on a sign-in. */
  ownKey?: true;
}

export interface AgentConnection {
  /** "demo" = a local catalog for exploring the UI; nothing is sent anywhere. */
  status: "connected" | "disconnected" | "demo";
  providerLabel?: string;
  models: AgentModel[];
  /** Which providers are installed on this PC, when the agent host said so. */
  installed?: { claude: boolean; codex: boolean };
}
