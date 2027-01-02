import { scenesIn } from "../../domain/scenes";
import type { ExportQuality, ExportSettings, LackingOriginal } from "../../adapter/client";
import type { Clip, Id, Project } from "../../domain/types";
import { clipEnd } from "../../domain/edits";
import { formatCompact } from "../../domain/time";

export type PresetId = "match" | "web1080" | "small720" | "custom";

/** The presets (20): the project's own settings, a 1080p web file and a smaller 720p one. */
export function presets(project: Project): { id: Exclude<PresetId, "custom">; label: string; settings: ExportSettings }[] {
  const { width, height } = project.sequence.frame;
  const fps = project.sequence.fps;
  // Captions shown in the viewer are burned in, as the engine does with a track that isn't hidden.
  const cc = project.sequence.captions;
  const captions = cc && !cc.hidden && cc.cues.length ? "burn" : "off";
  const base = { fps, format: "mp4-h264", audio: "aac-stereo", captions } as const;
  return [
    { id: "match", label: "Match project", settings: { ...base, width, height, bitrateMbps: 10 } },
    { id: "web1080", label: "1080p for the web", settings: { ...base, width: 1920, height: 1080, bitrateMbps: 8 } },
    { id: "small720", label: "720p, smaller file", settings: { ...base, width: 1280, height: 720, bitrateMbps: 4 } },
  ];
}

const same = (a: ExportSettings, b: ExportSettings) => (Object.keys(a) as (keyof ExportSettings)[]).every((k) => a[k] === b[k]);

/** Which preset these settings are; a manual change that matches none is Custom. */
export function presetOf(project: Project, s: ExportSettings): PresetId {
  return presets(project).find((p) => same(p.settings, s))?.id ?? "custom";
}

/** Each quality, in a few words, and its file against a standard one: about twice as big for 6 steps of the engine's CRF (26, 18, 14). */
export const QUALITIES: { value: ExportQuality; label: string; size: number }[] = [
  { value: "draft", label: "Draft, small file", size: 0.4 },
  { value: "standard", label: "Standard", size: 1 },
  { value: "high", label: "High, for uploading", size: 1.6 },
];

/** Bytes a video of these settings, length and quality takes, from its video bitrate. */
export const videoBytes = (s: ExportSettings, seconds: number, quality: ExportQuality = "standard") =>
  Math.round((s.bitrateMbps * 1_000_000 * seconds * QUALITIES.find((q) => q.value === quality)!.size) / 8);

/** "49 MB", "1.2 GB". */
export function formatBytes(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)} GB`;
  return `${Math.max(1, Math.round(n / 1e6))} MB`;
}

/** "1.2 of 2.1 GB", both in the unit of the whole. */
export function bytesOf(done: number, all: number): string {
  const [unit, per, digits] = all >= 1e9 ? ["GB", 1e9, 1] : ["MB", 1e6, 0];
  return `${(Math.min(done, all) / (per as number)).toFixed(digits as number)} of ${formatBytes(all).replace(` ${unit}`, "")} ${unit}`;
}

/** "About 12 seconds left" from the percent done and the time it took; null until there's enough to go on. */
export function timeLeft(percent: number, elapsedMs: number): string | null {
  if (percent < 3 || percent >= 100 || elapsedMs <= 0) return null;
  const left = Math.ceil(((elapsedMs / percent) * (100 - percent)) / 1000);
  if (left < 60) return `About ${left} ${left === 1 ? "second" : "seconds"} left`;
  const m = Math.round(left / 60);
  return `About ${m} ${m === 1 ? "minute" : "minutes"} left`;
}

/**
 * Media used on the timeline whose original is missing, with where it's used ("0:00 – 0:03"), and what a refused copy
 * lacks: an original only another version uses has no place on this timeline, and one that changed isn't missing.
 */
export function missingOriginals(project: Project, lacking: LackingOriginal[] = []): { assetId: Id; name: string; ranges: string[]; changed?: true }[] {
  const { clips, layers = [], fps } = project.sequence;
  const out: { assetId: Id; name: string; ranges: string[]; changed?: true }[] = [];
  for (const m of project.media) {
    const named = lacking.find((l) => l.assetId === m.id);
    if (m.status !== "missing" && !named?.changed) continue;
    const used = [
      ...clips.filter((c: Clip) => c.assetId === m.id).map((c) => ({ start: c.start, end: clipEnd(c) })),
      ...layers.filter((l) => l.shows?.includes(m.id)),
      // In a scene: where the film shows that.
      ...scenesIn(project.sequence).filter((s) => s.scene.uses?.includes(m.id)).map(({ clip }) => ({ start: clip.start, end: clipEnd(clip) })),
    ].sort((a, b) => a.start - b.start);
    if (!used.length && !named) continue;
    out.push({
      assetId: m.id,
      name: m.name,
      ranges: used.map((u) => `${formatCompact(u.start, fps)} – ${formatCompact(u.end, fps)}`),
      ...(m.status !== "missing" ? { changed: true as const } : {}),
    });
  }
  return out;
}

/** A name that is safe as a file or folder name on every desktop OS; the extension is added by the caller. */
export const safeName = (name: string) => name.replace(/[<>:"/\\|?*\u0000-\u001f]/g, "_").replace(/[. ]+$/, "").trim();
