import type { FixtureClient } from "../adapter/fixtureClient";
import { DEFAULT_CAPTION_STYLE } from "../domain/captions";
import type { Layer } from "../domain/layers";
import type { Clip, Cue, FilmScene, Id, MediaAsset, Project, Sequence, Track } from "../domain/types";

/*
 * A film of the shape of a real one, for tests and pictures of scenes: 16 scenes, 15 minutes and 1,319 layers, with voice,
 * music and captions that run across the cuts. Nothing of it is in the app: a client gets it by `putFilm`.
 */
const FPS = 30;
const s = (seconds: number) => Math.round(seconds * FPS);
const NAMES = ["Before dawn", "The first boats", "Ice and rope", "The market opens", "Names on the boards", "A kitchen at six", "The long pier", "Bread", "The school run", "The repair yard", "The lighthouse keeper", "Weather", "Everything at noon", "Coming back", "Lights", "The last boat"];
const LONG = [58, 47, 62, 55, 71, 49, 66, 38, 52, 73, 58, 44, 69, 57, 61, 40];
const LAYERS = [82, 64, 118, 96, 262, 71, 88, 40, 77, 134, 84, 59, 41, 33, 42, 28];
/** Without sound of their own. */
const MUTE = new Set([3, 8, 12, 15]);
const LINES = ["The harbour is awake", "before anyone sees it.", "First come the boats,", "then the ice,", "and then the names", "of everyone who went out.", "Nobody talks much.", "You hear the ropes,", "the gulls,", "and somebody’s radio."];

export const sceneIdOf = (n: number): Id => `scene-${n}`;
const track = (ref: string, role: Track["role"]): Track => ({ id: `t-${ref}`, ref, role, initialRole: role, hidden: false, muted: false, locked: false, soloed: false, color: null });
const picture = (id: Id, name: string, n: number): MediaAsset => ({ id, name, kind: "image", duration: s(60), width: 1280, height: 720, hasAudio: false, url: `/demo/scene-${n}.jpg`, thumbnailUrl: `/demo/scene-${n}.jpg`, status: "ready", addedAt: 0 });
const sound = (id: Id, name: string, seconds: number): MediaAsset => ({ id, name, kind: "audio", duration: s(seconds), hasAudio: true, status: "ready", addedAt: 0 });
const words = (id: Id, text: string, start: number, end: number): Layer => ({ id, kind: "text", words: text, start: s(start), end: s(end), x: 960, y: 540, opacity: 100, size: 96, color: "#ffffff" }) as Layer;

/** What is in a scene. The numbers are always the same: a test can count on them. */
function inside(n: number, frame: Sequence["frame"]): Sequence {
  const long = LONG[n - 1]!;
  let r = n * 7331;
  const some = () => ((r = (r * 16807) % 2147483647) / 2147483647);
  const layers = Array.from({ length: LAYERS[n - 1]! }, (_, i): Layer => {
    const at = i === 0 ? 0 : some() * (long - 3);
    const last = i === 1 ? long : Math.min(long, at + 1 + some() * 6);
    return i % 3 ? words(`w${i}`, LINES[i % LINES.length]!, at, last) : ({ id: `g${i}`, kind: "vector", start: s(at), end: s(last), x: 300, y: 300, opacity: 100 } as Layer);
  });
  const cuts = [0, Math.round(long * 0.35), Math.round(long * 0.7), long];
  const clips: Clip[] = cuts.slice(1).map((to, i) => ({ id: `p${i}`, trackId: "t-V1", assetId: `film-${((n + i * 5) % 16) + 1}`, still: true, start: s(cuts[i]!), sourceIn: 0, duration: s(to - cuts[i]!) }));
  if (!MUTE.has(n)) clips.push({ id: "s0", trackId: "t-A1", assetId: "gulls", start: 0, sourceIn: 0, duration: s(long) });
  return { fps: FPS, frame, tracks: [track("V1", "video"), track("A1", "audio")], clips, layers };
}

export function sceneFilm(): { film: Project; scenes: Map<Id, Sequence> } {
  const frame = { width: 1920, height: 1080, backdrop: "#000000" } as Sequence["frame"];
  const scenes = new Map(NAMES.map((_, i) => [sceneIdOf(i + 1), inside(i + 1, frame)]));
  const clips: Clip[] = [];
  let at = 0;
  for (const [i, long] of LONG.entries()) {
    const n = i + 1;
    const place = { scene: { id: sceneIdOf(n) }, assetId: `sequence:${sceneIdOf(n)}`, start: s(at), sourceIn: 0, duration: s(long) };
    clips.push({ id: `c-${n}`, trackId: "t-V1", ...place, ...(MUTE.has(n) ? {} : { linkId: `l-${n}` }) });
    if (!MUTE.has(n)) clips.push({ id: `a-${n}`, trackId: "t-A1", ...place, linkId: `l-${n}` });
    at += long;
  }
  const spoken = [[4, 71], [76, 139], [147, 236], [241, 330], [338, 402], [411, 520], [527, 566], [574, 668], [676, 790], [798, 852], [862, 893]] as const;
  for (const [i, [from, to]] of spoken.entries()) clips.push({ id: `v-${i + 1}`, trackId: "t-A2", assetId: "voice", start: s(from), sourceIn: s(from), duration: s(to - from) });
  for (const [id, from, to] of [["theme", 0, 312], ["quiet", 318, 641], ["close", 655, 900]] as const) clips.push({ id: `m-${id}`, trackId: "t-A3", assetId: id, start: s(from), sourceIn: 0, duration: s(to - from) });
  const cues: Cue[] = [];
  for (const [from, to] of spoken) for (let t: number = from, i = 0; t < to - 3; i++) {
    const long = 2.1 + ((i * 7) % 5) * 0.4;
    cues.push({ id: `cue-${cues.length}`, start: s(t), end: s(t + long), text: LINES[cues.length % LINES.length]! });
    t += long + (i % 6 === 5 ? 3 : 0.25);
  }
  const known: FilmScene[] = NAMES.map((name, i) => ({ id: sceneIdOf(i + 1), name, runs: s(LONG[i]!), layers: LAYERS[i]!, clips: 3, sounds: MUTE.has(i + 1) ? 0 : 1, picture: `/demo/scene-${i + 1}.jpg` }));
  const media = [...NAMES.map((_, i) => picture(`film-${i + 1}`, `harbour-${i + 1}.jpg`, i + 1)), sound("gulls", "gulls.wav", 90), sound("voice", "voice.wav", 900), sound("theme", "harbour-theme.m4a", 320), sound("quiet", "low-tide.m4a", 330), sound("close", "harbour-theme-end.m4a", 250)];
  const film: Project = {
    id: "p-scenes",
    name: "How a harbour wakes",
    path: "~/Tomada/How a harbour wakes.toma",
    modifiedAt: 0,
    folders: [],
    media,
    sequence: {
      fps: FPS,
      frame,
      tracks: [track("V1", "video"), track("A1", "audio"), track("A2", "audio"), track("A3", "music")],
      clips,
      layers: [words("title", "How a harbour wakes", 1, 8), words("two", "The town", 293, 299), words("three", "The day turns", 673, 679)],
      captions: { id: "cc", cues, style: { ...DEFAULT_CAPTION_STYLE } },
      scenes: known,
    },
  };
  return { film, scenes };
}

/** Gives it to a client. `change`: something about it that is different this time. */
export function putSceneFilm(client: FixtureClient, change?: (made: ReturnType<typeof sceneFilm>) => void): Id {
  const made = sceneFilm();
  change?.(made);
  client.putFilm(made.film, made.scenes);
  return made.film.id;
}
