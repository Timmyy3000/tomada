import { formatCompact } from "../../domain/time";
import type { EngineErrorCode } from "./mcp";
import { parseTime, toNumber } from "./time";

/*
 * Engine refusals in plain words. The engine's messages are written for
 * agents: they carry op indexes, branch names, revision numbers and engine
 * ids. People see the sentence from `plainError`; the engine's own text stays
 * available as `detail` (the notice's Details disclosure, and console.warn).
 *
 * Every rule falls back to the cleaned engine text, never to an empty message.
 * Messages this client writes itself (mapping.ts) are already plain and pass
 * through unchanged.
 */

export interface PlainError {
  /** One or two plain sentences for the notice. */
  text: string;
  /** The engine's own words, when they differ from `text`. */
  detail?: string;
  /** `text` is this client's own complete sentence (EngineError.own), not a rewording of the engine's. */
  own?: true;
}

/** `ops[2]: ` at the start of a batch refusal. */
const OP_INDEX = /^ops\[\d+\]:\s*/;
/** The batch footer the engine adds after an op is refused. */
const NOT_COMMITTED = /\.?\s*Nothing was committed; branch\s+(?:"[^"]*"|\S+)\s+is still at revision\s+\d+\.?\s*$/;

/** Strip the op index and the "Nothing was committed…" footer; end with a full stop and a capital. */
export function cleanEngineMessage(message: string): string {
  let m = message.trim().replace(OP_INDEX, "").replace(NOT_COMMITTED, "").trim();
  if (!m) return "";
  m = m[0]!.toUpperCase() + m.slice(1);
  return /[.!?…]$/.test(m) ? m : `${m}.`;
}

/** "850 MB", "1.2 GB", from the engine's whole megabytes. */
const megabytes = (n: string) => (Number(n) >= 1000 ? `${(Number(n) / 1000).toFixed(1)} GB` : `${n} MB`);

/** What people call the three things that are drawn, in a sentence about one of them. */
const LYING: Record<string, string> = { layer: "A text or graphic", clip: "A clip", caption: "A caption" };
/** "1:23" of the engine's exact seconds, which can be a fraction. */
const clockOf = (t: string) => formatCompact(Math.floor(toNumber(parseTime(t))), 1);

/** Engine track numbers are 0-based; people see V1, A1. */
const trackName = (stream: string, n: string) => `${/^audio$/i.test(stream) ? "A" : "V"}${Number(n) + 1}`;

/**
 * Known engine sentences, matched against the cleaned message (no op index or
 * footer). Names come from the engine as JSON-style quoted strings. Each
 * pattern names its own groups; anything that doesn't match falls through.
 */
const RULES: { re: RegExp; say: (g: string[]) => string }[] = [
  // Effect refusals (0.29), all invalid_op.
  // What is done to one of two linked clips is done to both (0.50.0): the engine's own reason stays under Details.
  { re: /^Clip "[^"]*", which is linked to "[^"]*":/, say: () => "The clip it’s linked to can’t follow. Separate the two to change only this one." },
  // set_speed (0.51.0).
  { re: /^(?:Clip|A hold of clip) "[^"]*".* needs \S+ s more room before clip/i, say: () => "The next clip is in the way. Let the later clips move along." },
  { re: /^Clip "[^"]*"(?:, which is linked to "[^"]*",)? has to move along to/i, say: () => "The later clips can’t all move along: another clip is in the way of one of them, or of its sound. Move or trim that one first." },
  { re: /^Clip "[^"]*" would be at .* to stay in step, where clip/i, say: () => "Its picture or sound would land on another clip. Move or trim that one first." },
  { re: /^The hold cuts the sound of clip/i, say: () => "The sound fades in or out at this frame. Hold another frame, or shorten the fade first." },
  { re: /^the blurs of clip "[^"]*" add up to/i, say: () => "This clip’s blur is already at its limit." },
  { re: /^clip "[^"]*" has no effect "[^"]*"/i, say: () => "That effect isn’t on this clip any more." },
  { re: /^clip "[^"]*" already has an effect with id/i, say: () => "That effect is already on this clip." },
  { re: /^clip "[^"]*" is an audio clip; effects need a video clip/i, say: () => "Effects go on picture clips, not sound." },
  { re: /^a clip holds at most (\d+) effects/i, say: ([n]) => `A clip holds at most ${n} effects.` },
  { re: /^a blur radius must be from/i, say: () => "A blur radius is 0 to 100 px." },
  {
    re: /^"(.+)" has (\d+) audio channels/i,
    say: ([name, n]) => `${name} can’t be added yet: its sound has ${n} channels, and only mono and stereo sound is supported.`,
  },
  {
    // "photo.jpg" is 12000 by 9000; a picture may have 64 million pixels. Import a smaller copy
    re: /^"(.+)" is (\d+) by (\d+); a picture may have (\d+) million pixels/i,
    say: ([name, w, h, most]) => `${name} is too large at ${w} × ${h}. An image can have up to ${most} million pixels. Import a smaller copy.`,
  },
  { re: /^"(.+)" is no longer a PNG, JPEG or WebP picture/i, say: ([name]) => `${name} has changed since it was imported. Import it again to use the new version.` },
  { re: /^"(.+)" has no audio stream/i, say: ([name]) => `${name} has no sound.` },
  { re: /^"(.+)" has no video stream/i, say: ([name]) => `${name} has no picture.` },
  {
    // clip "a" would overlap "b" (1 .. 2) on Audio track 0; use another track or move it
    re: /^Clip "[^"]*" would overlap "[^"]*" \([^)]*\) on (\w+) track (\d+)/i,
    say: ([stream, n]) => `That would overlap another clip on ${trackName(stream!, n!)}.`,
  },
  {
    // source_in + duration is 3 s but the video of "x.mp4" ends at 2 s (…); shorten the clip to at most 1 s
    re: /^Source_in \+ duration is .* but the (?:video|audio) of "(.+)" ends at /i,
    say: ([name]) => `That runs past the end of ${name}.`,
  },
  { re: /^A text with number holds \{number\} once/i, say: () => "Keep {number} in the text, once: that’s where the number that counts stands." },
  { re: /^The text holds \{number\} and the layer has no number/i, say: () => "{number} is where a counting number stands, and this text has none. Ask the chat for one, or write it without the brackets." },
  { re: /^Source_in is .* and the (?:video|audio) of "(.+)" ends at /i, say: ([name]) => `That starts past the end of ${name}.` },
  { re: /^Clip "[^"]*" would start at .* before the start of the timeline/i, say: () => "That would start before the beginning of the timeline." },
  { re: /^Media "[^"]*" is not imported/i, say: () => "That media isn’t in this project any more. Import it again." },
  { re: /^Clip "[^"]*" uses media \S+ which is not imported/i, say: () => "A clip uses media that isn’t in this project any more. Import it again." },
  { re: /^No clip with id /i, say: () => "That clip isn’t in the project any more." },
  { re: /^A clip with id "[^"]*" already exists/i, say: () => "A clip with that id is already there. Try again." },
  { re: /^Track must be between 0 and (\d+)/i, say: ([max]) => `There can be at most ${Number(max) + 1} tracks of each kind.` },
  { re: /^\w+ changes nothing/i, say: () => "Nothing to change there." },
  { re: /^Start and source_in must not be negative/i, say: () => "That would start before the beginning of the timeline." },
  { re: /^Duration must be greater than zero/i, say: () => "A clip needs to be at least one frame long." },
  { re: /^This project has no timeline/i, say: () => "This project has no video timeline, so clips can’t be placed in it." },
  // Sound edits: level changes (set_gain) and fades.
  { re: /^Trimming the .* would cut into level change /i, say: () => "Couldn’t trim: this clip has a volume change there." },
  { re: /^Clip "[^"]*" would be .* less than its fades need/i, say: () => "Couldn’t trim: the clip would be shorter than its fades." },
  { re: /^A cut at .* is inside the fade /i, say: () => "Couldn’t split there: it’s inside a fade." },
  { re: /^A cut at .* crosses level change /i, say: () => "Couldn’t split there: it’s inside a volume change." },
  { re: /^Clips "[^"]*" and "[^"]*" cannot be joined: (.*)$/i, say: ([why]) => `Couldn’t join: ${joinReason(why!)}` },
  { re: /^(?:Font|Svg|Background) .* is not an imported /i, say: () => "That file isn’t in this project any more. Import it again." },
  { re: /^Replacing characters .* would cut through or empty the named range/i, say: () => "Couldn’t change that text: it would break a styled part of it." },
  // Hide and lock (0.41).
  { re: /^(Video|Audio) track (\d+) is locked; unlock it/i, say: ([stream, n]) => `${trackName(stream!, n!)} is locked. Unlock it first.` },
  // Groups with clips and captions in them (0.52.0).
  { re: /^(?:Clip|Caption) "[^"]*" of group "([^"]*)" would (?:start at .* before the timeline|be at)/i, say: ([group]) => `“${group}” can’t go there: another clip or caption is in the way, or the film begins.` },
  { re: /^(?:Clip|Caption) "[^"]*"(?: would come into what)? is locked with its group "([^"]*)"/i, say: ([group]) => `The group “${group}” is locked. Unlock it first.` },
  { re: /^(?:A transition of a clip|Transition "[^"]*" is on clip "[^"]*", which) is locked with its group "([^"]*)"/i, say: ([group]) => `The group “${group}” is locked. Unlock it first.` },
  { re: /^Group "([^"]*)" has captions in it(?: or behind it)?, and the caption track is locked/i, say: ([group]) => `“${group}” has captions in it, and the captions are locked. Unlock them first.` },
  { re: /^Group "([^"]*)" is drawn with a shutter of its own/i, say: ([group]) => `“${group}” has motion blur of its own. Ask the chat to remove it, then ungroup.` },
  // Groups drawn as one picture (0.54.0).
  { re: /^Group "([^"]*)" has .*drawn as one picture, .*: transition /i, say: ([group]) => `“${group}” is shown as one picture, and a transition joins a clip in it to one outside. Remove the transition, or put both clips in the group.` },
  { re: /^Group "([^"]*)" has .*drawn as one picture, /i, say: ([group]) => `“${group}” is shown as one picture, so nothing else can lie between its parts. Put it in the group too, or above or below all of it.` },
  { re: /^Group "([^"]*)" has clips in it, and a clip is scaled the same/i, say: ([group]) => `“${group}” is stretched in one direction, and clips can’t be. Ask the chat to scale it the same both ways first.` },
  // A part of the film made into a scene, and one taken apart (docs/film-scenes.md): what would look or sound different.
  { re: /^(Layer|Clip|Caption) "[^"]*" is drawn (?:under|over) .* at (\S+) s, and would be (?:under|over) the whole scene/i, say: ([kind, at]) => `${LYING[kind!.toLowerCase()]} that isn’t selected lies between them in the picture at ${clockOf(at!)}. Select it too, or move it away.` },
  { re: /^(?:Layer|Clip|Caption) "[^"]*" is drawn under .* at (\S+) s, and would be over it with(?:out)? the scene between them/i, say: ([at]) => `Two things that lie over each other at ${clockOf(at!)} would change places in the picture. Move one of them away first.` },
  { re: /^(Layer|Clip|Caption) "[^"]*" is drawn over the scene and its caption/i, say: ([kind]) => `${LYING[kind!.toLowerCase()]} lies over the captions of this scene, and the film’s captions lie over everything. Move one of them away first.` },
  { re: /^Clip "[^"]*" lies on video track (\d+) at (\S+) s, where the scene would/i, say: ([n, at]) => `Another clip is on ${trackName("video", n!)} at ${clockOf(at!)}, where the scene would lie. Select it too, or move it to another track.` },
  { re: /^Group "([^"]*)" has something set on it, and .* would go into the scene/i, say: ([group]) => `Only some of the group “${group}” is selected. Select all of it, or none.` },
  { re: /^Transition "[^"]*" goes from clip .* would go into the scene/i, say: () => "A transition joins one of these clips to one that isn’t selected. Select both, or remove the transition first." },
  { re: /^Clip "[^"]*" is turned down under clip .* a scene hears only its own sound/i, say: () => "One of these sounds gets quieter under another that isn’t selected. Select both, or leave it out." },
  { re: /^Layer "[^"]*" has no end, so it stays to the end of the film/i, say: () => "One of these texts or graphics stays to the end of the film, and the scene ends before that. Give it an end first, or leave it out." },
  { re: /\bName both, or neither/i, say: () => "Something here moves along with something that isn’t selected. Select both, or neither." },
  { re: /^The film shows sequence "[^"]*" from .* Let clip /i, say: () => "The film shows only a part of this scene, and something in it can’t be cut off there. Let the film show all of it first." },
  { re: /^Caption "[^"]*" would go into the scene, and the caption track is locked/i, say: () => "The captions are locked. Unlock them first." },
  { re: /^The caption track of sequence "[^"]*" is locked/i, say: () => "The captions in this scene are locked. Open the scene and unlock them first." },
  { re: /^The captions of sequence "[^"]*" would come into the film, whose caption track is locked/i, say: () => "The film’s captions are locked. Unlock them first." },
  { re: /^The captions of sequence .* look different from those of the film/i, say: () => "The captions in this scene look different from the film’s, and a film has one look for all of them. Make them alike first." },
  { re: /^Clip "[^"]*" in group .* would be turned down under clip/i, say: () => "A sound in this scene would get quieter under one of the film’s. Turn that off inside the scene first." },
  { re: /^Clip "[^"]*", the sound of the scene, has a fade or a level that changes/i, say: () => "The sound of this scene has a fade or a volume change in the film. Take that off first, and make it inside the scene." },
  { re: /^Clip "[^"]*", which shows the scene, is hidden/i, say: () => "The scene is hidden. Show it first." },
  { re: /^Video track \d+ of sequence .* is hidden or locked/i, say: () => "A track inside this scene is hidden or locked. Change that first." },
  { re: /^Clip .* show and play different parts of sequence/i, say: () => "The picture and the sound of this scene show different parts of it. Give both the same start and end first." },
  { re: /^Layer "[^"]*" in sequence .* Give it a start and a duration/i, say: () => "A text or graphic in this scene has no end of its own. Give it one inside the scene first." },
  // Held at a point of a 3D scene (0.100.0, docs/scenes.md there).
  { re: /\bholds? on to a point of "[^"]*", (?:and there is no such layer|which is no 3D scene)/i, say: () => "Something is held at a point in this 3D scene. Let go of it first, or delete both together." },
  { re: /^Group "([^"]*)" holds on to a point of a 3D scene as one, and without it/i, say: ([group]) => `“${group}” is held at a point in a 3D scene. Let go of it first, then ungroup.` },
  { re: /^Group "([^"]*)" holds on to a point of a 3D scene, and only texts and drawings can do that/i, say: ([group]) => `“${group}” is held at a point in a 3D scene, so only text and graphics can be in it.` },
  { re: /^Group "([^"]*)" holds on to a point of a 3D scene, and (?:so does|.* follows a clip)/i, say: ([group]) => `“${group}” is held at a point in a 3D scene, so nothing in it can be held or follow a clip by itself.` },
  { re: /^Group "([^"]*)" holds on to a point of a 3D scene, and dx and dy/i, say: ([group]) => `“${group}” is held at a point in a 3D scene. Let go of it to move it, or ask the chat.` },
  { re: /^Cues cannot overlap/i, say: () => "A caption would land on another one. Move or shorten one of them first." },
  { re: /^The caption track is locked/i, say: () => "The captions are locked. Unlock them first." },
  { re: /^Clip "[^"]*" would be .* linked clips are in one group or in none/i, say: () => "A clip and its sound are in one group or in none. Separate them first." },
  { re: /^(?:Layer "[^"]*" is locked with its group|Group) "([^"]*)"(?: is locked|; unlock that first)/i, say: ([group]) => `The group “${group}” is locked. Unlock it first.` },
  { re: /^Layer "[^"]*" is locked; unlock it/i, say: () => "That text or graphic is locked. Unlock it first." },
  {
    // Any refusal of a file by what it holds: "…. The engine reads MP4, … and OGG files, and … under one of those names,
    // by what they hold and not by their name, …". The kinds are the engine's to word (src/media.rs READS).
    re: /\bThe engine reads (.+?), by what /i,
    say: ([kinds]) => `Tomada can’t read this file as video, sound or an image: it’s damaged, or another kind of file. It reads ${kinds}, by what is in them and not by their name. Convert it to one of those and import that.`,
  },
  // Export (render_range).
  {
    re: /^"(?:.*\/)?([^"/]+)" already exists; pass overwrite/i,
    say: ([name]) => `${name} already exists, and Tomada never replaces a file. Move or rename it, then try again.`,
  },
  // An Editable project copy (project_export).
  {
    re: /^"(?:.*\/)?([^"/]+)" already exists; choose a new name/i,
    say: ([name]) => `There’s already something called ${name} there. Choose another folder name.`,
  },
  {
    re: /^A folder named "(.+)" cannot be opened on every system; "(.+)" can/i,
    say: ([name, other]) => `Windows can’t have a folder called ${name}. Try ${other}.`,
  },
  {
    re: /^This needs (\d+) MB free on the disk and it has (\d+) MB/i,
    say: ([need, free]) => `There isn’t enough free space. It needs ${megabytes(need!)} and the disk has ${megabytes(free!)}.`,
  },
  { re: /^The folder "([^"]*)" does not exist, so/i, say: ([dir]) => `The ${dir === "." ? "" : `${dir} `}folder doesn’t exist in the workspace.` },
  // As engines before 0.49.0 say it.
  { re: /^The directory of "(?:(.*)\/)?[^"/]+" does not exist/i, say: ([dir]) => `The ${dir ? `${dir} ` : ""}folder doesn’t exist in the workspace.` },
  {
    re: /^A render is limited to (\d+) frames/i,
    say: ([n]) => `The timeline is too long to export in one go. The limit is ${Number(n).toLocaleString("en-US")} frames.`,
  },
  { re: /^An \.mp4 needs even canvas dimensions/i, say: () => "MP4 needs an even frame width and height, and this project’s frame size is odd." },
  {
    // "the file at "media/x.mp4" has changed since it was imported (sha256 is now …)"
    re: /^The file at "(?:.*\/)?([^"/]+)" has changed since it was imported/i,
    say: ([name]) => `${name} has changed since it was imported. Import it again to use the new version.`,
  },
  {
    // "<wanted> is not at "media/x.mp4"; restore the file, or import it from where it is now with media_import"
    re: /is not at "(?:.*\/)?([^"/]+)"; restore the file/i,
    say: ([name]) => `${name} isn’t where it was imported from. Put it back, or import it again from its new place.`,
  },
];

/** Why two clips can't be joined, from the reason after "cannot be joined:". */
function joinReason(why: string): string {
  if (/same clip/i.test(why)) return "that’s the same clip.";
  if (/not on the same track/i.test(why)) return "the clips are on different tracks.";
  if (/the second must start where the first ends/i.test(why)) return "the second clip doesn’t start where the first ends.";
  if (/does not go on from there/i.test(why)) return "the second clip doesn’t carry on from the first in the same media.";
  if (/pictures are not drawn alike/i.test(why)) return "the clips are placed or framed differently.";
  if (/fade at the cut/i.test(why)) return "there’s a fade where they meet.";
  if (/levels differ/i.test(why)) return "the clips have different volumes.";
  if (/motion blur differs/i.test(why)) return "the clips have different motion blur.";
  if (/level change with id/i.test(why)) return "both clips have a volume change that can’t be merged.";
  return "these clips can’t be joined.";
}

/**
 * Engine op and field names (set_gain, source_in) are for agents. Text that
 * still names one after the rules gets a generic sentence; the engine's words
 * stay under Details. Quoted names (files, clip ids) don't count.
 */
const OP_NAME = /\b[a-z]+(?:_[a-z0-9]+)+\b/i;
const namesOp = (text: string) => OP_NAME.test(text.replace(/"[^"]*"/g, ""));

/** Codes whose message is never shown as is: one fixed sentence each. */
const FIXED: Partial<Record<EngineErrorCode, string>> = {
  stale_revision: "This project changed elsewhere. Showing the latest version; your change wasn’t applied.",
  batch_conflict: "That change clashed with one already saved, so nothing was changed. Try again.",
  nothing_to_undo: "There’s nothing left to undo.",
  corrupt: "This project file looks damaged, so Tomada won’t change it.",
  io: "Tomada couldn’t read or write a file. Check there’s free space and that the folder can be written to.",
  render: "Tomada couldn’t draw that frame.",
  protocol: "Tomada couldn’t understand the engine’s answer. Try again, and restart Tomada if it keeps happening.",
  timeout: "The engine is taking too long to answer. The change may still go through, so check the timeline before trying again.",
  engine_exited: "The engine stopped. Choose Restart engine to keep editing.",
  unsafe_path: "That file is outside the project’s workspace folder, so Tomada won’t use it.",
  media: "Tomada couldn’t read or write a media file.",
  effect_not_allowed: "This project uses effects made on another computer. Show a clip that uses one in the viewer and choose Allow effects, then try again.",
  no_space: "There isn’t enough free space on the disk.",
  out_of_memory: "The computer ran out of memory, so this was stopped and nothing was kept. Close other programs, then try again.",
};

/**
 * The plain sentence for an engine error code and message. Known sentences are
 * rephrased; codes whose messages aren't for people get a fixed sentence
 * (FIXED); anything else
 * (invalid_op, not_found, unsupported, invalid_request, unknown codes) shows the
 * cleaned engine text.
 */
export function plainEngineError(code: string, message: string): PlainError {
  const raw = message ?? "";
  const cleaned = cleanEngineMessage(raw);
  let text: string | undefined;
  let ruled = false;
  for (const rule of RULES) {
    const m = rule.re.exec(cleaned);
    if (!m) continue;
    try {
      const said = rule.say(m.slice(1)).trim();
      if (said) {
        text = said;
        ruled = true;
      }
    } catch {
      /* fall through to the cleaned text */
    }
    break;
  }
  text ??= FIXED[code as EngineErrorCode] ?? (cleaned || "That didn’t work.");
  // Only the engine's own text can name an op: rule sentences carry unquoted file names (DJI_0001.MP4).
  if (!ruled && namesOp(text)) text = "Tomada couldn’t make that change.";
  return text === raw.trim() || !raw.trim() ? { text } : { text, detail: raw };
}

/** Anything thrown by a client: engine-shaped errors are rephrased, others keep their message. */
export function plainError(e: unknown): PlainError {
  const err = (e ?? {}) as { code?: unknown; message?: unknown; own?: unknown };
  const message = typeof err.message === "string" ? err.message : typeof e === "string" ? e : "";
  if (err.own === true && message.trim()) return { text: message.trim(), own: true };
  if (typeof err.code === "string") return plainEngineError(err.code, message);
  return { text: message.trim() || "That didn’t work." };
}
