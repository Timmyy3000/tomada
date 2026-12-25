import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import { unplayableOf, useUnplayableVersion } from "../../adapter/playability";
import { sequenceDuration } from "../../domain/edits";
import { usePreview } from "../preview/store";
import type { Clip, Frames, MediaAsset, Project, Sequence, Track } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { planOf } from "./picturePlan";
import { PictureQueue, type Failure, type Stretch } from "./pictureQueue";

/**
 * How long a prepared stretch is (seconds): while playing, nothing of one shows until all of it is drawn, so it is short.
 * ponytail: each costs the engine about half a second over its frames; frames straight from the engine end that.
 */
export const STRETCH_S = 0.5;
/**
 * No more than this is prepared from the playhead on (seconds), playing and paused: the graphics card is the person's
 * too, and every edit starts it again.
 */
const AHEAD_S = { playing: 10, paused: 5 };
/**
 * A paused playhead that moved, or an edit, less than this ago (ms): only its own frame is drawn. The engine answers one
 * call at a time, so a stretch begun between two moves of a scrub would keep the next frame waiting.
 */
const STANDS_MS = 500;
/** The largest image the page draws itself: what most phones and cameras take. */
const MOST_IMAGE_PIXELS = 25_000_000;
/** No input, playback or edit for this long: files the project no longer uses may be deleted. */
const IDLE_MS = 10_000;

/** Whether nothing has happened for IDLE_MS: no input, and none of `busy` changed. */
function useIdle(playing: boolean, ...busy: unknown[]): boolean {
  const [idle, setIdle] = useState(false);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const active = () => {
      setIdle(false);
      clearTimeout(timer);
      if (!playing) timer = setTimeout(() => setIdle(true), IDLE_MS);
    };
    active();
    const events = ["pointermove", "pointerdown", "keydown", "wheel"] as const;
    events.forEach((e) => window.addEventListener(e, active, { capture: true, passive: true }));
    return () => {
      clearTimeout(timer);
      events.forEach((e) => window.removeEventListener(e, active, { capture: true }));
    };
  }, [playing, ...busy]);
  return idle;
}

/** Whether none of `deps` has changed for `ms`. */
function useSettled(ms: number, ...deps: unknown[]): boolean {
  const now = useMemo(() => ({}), deps); // eslint-disable-line react-hooks/exhaustive-deps
  const [since, setSince] = useState<object | null>(null);
  useEffect(() => {
    const timer = setTimeout(() => setSince(now), ms);
    return () => clearTimeout(timer);
  }, [now, ms]);
  return since === now;
}

/** Whether the person is in this window. Beside another one they work in, or hidden, nothing is prepared. */
function useInFront(): boolean {
  const [front, setFront] = useState(() => document.visibilityState !== "hidden");
  useEffect(() => {
    const here = () => setFront(true);
    const away = () => setFront(false);
    // Shown again without a focus event of its own, it is in front only when it has the focus.
    const seen = () => setFront(document.visibilityState !== "hidden" && document.hasFocus());
    window.addEventListener("focus", here);
    window.addEventListener("blur", away);
    document.addEventListener("visibilitychange", seen);
    return () => {
      window.removeEventListener("focus", here);
      window.removeEventListener("blur", away);
      document.removeEventListener("visibilitychange", seen);
    };
  }, []);
  // The floating preview is there to be watched from another app.
  const floating = usePreview((s) => s.small !== null);
  return front || floating;
}

const TRACK: Track = { id: "engine-picture", ref: "V0", role: "video", initialRole: "video", hidden: false, muted: false, locked: false, soloed: false, color: null };

/** Whether a clip is a prepared stretch, not one of the project's. */
export const isPrepared = (c: Clip) => c.trackId === TRACK.id;

/** The stretches that need the engine, on a fixed grid so an edit moves none of the others. */
export function stretchesOf(plan: ReturnType<typeof planOf>, total: Frames, fps: number): Stretch[] {
  const size = Math.max(1, Math.round(STRETCH_S * fps));
  const out: Stretch[] = [];
  for (let from = 0; from < total; from += size) {
    const to = Math.min(from + size, total);
    if (plan.engineOnly(from, to)) out.push({ from, to, key: plan.key(from, to) });
  }
  return out;
}

/**
 * The project with each prepared stretch as a clip on a track over all others. It covers the frame, so the viewer
 * plays it as it plays any clip: loaded ahead of its cut, held over a late one. Pictures only: the sound is still
 * mixed from the project's own clips.
 */
export function withPrepared(seq: Sequence, media: MediaAsset[], stretches: Stretch[], ready: ReadonlyMap<string, string>): { seq: Sequence; media: MediaAsset[] } {
  const done = stretches.filter((s) => ready.has(s.key));
  if (!done.length) return { seq, media };
  const id = (s: Stretch) => `${TRACK.id}:${s.key}`;
  const clips = done.map((s): Clip => ({ id: id(s), trackId: TRACK.id, assetId: id(s), start: s.from, sourceIn: 0, duration: s.to - s.from }));
  const assets = done.map((s): MediaAsset => ({ id: id(s), name: "Preview", kind: "video", duration: s.to - s.from, width: seq.frame.width, height: seq.frame.height, hasAudio: false, url: ready.get(s.key)!, status: "ready", addedAt: 0 }));
  return { seq: { ...seq, tracks: [TRACK, ...seq.tracks], clips: [...seq.clips, ...clips] }, media: [...media, ...assets] };
}

/** How long a paused picture stands before it is kept for Home. */
const KEEP_AFTER_MS = 400;

export interface ShownPicture {
  /** The project's picture side, prepared stretches included. */
  seq: Sequence;
  media: MediaAsset[];
  /** The engine's frame to draw over everything, or null. */
  still: string | null;
  /** The last of its frames shown, for as long as the viewer's own picture of this place hasn't loaded. */
  last: string | null;
  /** Playing over what isn't drawn yet: the last right picture stays, never the footage without what lies over it. */
  holding: boolean;
  /** The picture on screen is the engine's, captions and all. */
  whole: boolean;
  /** Something here isn't drawn yet: "preparing", held until an export ends or Tomada is in front again, or why it couldn't be. */
  missing: "preparing" | "exporting" | "away" | Failure | null;
  /** Try again what failed. */
  retry: () => void;
}

/**
 * The engine's picture where the viewer needs it: its own frame at a paused playhead, and prepared stretches to play
 * where something shows that the viewer can't draw (picturePlan.ts).
 * `on`: false while the viewer shows something the engine doesn't have (a source file, a change being tried).
 * `covered`: the live preview is on screen instead. What was drawn before that is never the last picture afterwards.
 */
export function useEnginePicture(project: Project, frame: Frames, playing: boolean, on: boolean, covered = false): ShownPicture {
  const client = useEditor((s) => s.client);
  const api = useEditorApi();
  const seq = project.sequence;
  const total = sequenceDuration(seq);
  const findings = useUnplayableVersion();
  // Every edit, the app's or an agent's, gives a new project object.
  const source = useMemo(() => {
    const engine = client.enginePicture?.(project.id) ?? null;
    if (!engine) return null;
    const unplayable = new Set(project.media.filter((m) => (unplayableOf(m)?.part ?? "sound") !== "sound").map((m) => m.id));
    // A photo this large is slow and heavy for the page to draw; the engine draws from a copy as large as it shows.
    for (const m of project.media) if (m.kind === "image" && (m.width ?? 0) * (m.height ?? 0) > MOST_IMAGE_PIXELS) unplayable.add(m.id);
    const clear = new Set(project.media.filter((m) => m.clear).map((m) => m.id));
    const plan = planOf(engine.state, engine.fps, (media) => !unplayable.has(media), (media) => clear.has(media));
    return { engine, plan, stretches: stretchesOf(plan, total, seq.fps) };
  }, [client, project, total, seq.fps, findings]);

  const [drawn, redraw] = useReducer((n: number) => n + 1, 0);
  const queueRef = useRef<PictureQueue | null>(null);
  const queue = (queueRef.current ??= new PictureQueue(redraw));
  const shownProject = useRef(project.id);
  if (shownProject.current !== project.id) {
    shownProject.current = project.id;
    queue.clear();
  }
  useEffect(() => () => queue.set(null), [queue]);

  const stale = useRef<ReadonlySet<string>>(new Set());
  if (covered) stale.current = new Set(queue.stills.keys());
  const active = on && !covered && source && total > 0 ? source : null;
  const stillKey = active && !playing && frame < total ? active.plan.key(frame, frame + 1) : null;
  // While playing the order only changes from one stretch to the next.
  const playhead = playing ? Math.floor(frame / (STRETCH_S * seq.fps)) * STRETCH_S * seq.fps : frame;
  const exporting = useEditor((s) => s.exporting || s.projectCopy?.status === "running");
  const idle = useIdle(playing, active, playhead);
  const front = useInFront();
  const stands = useSettled(STANDS_MS, active, playing, playhead);
  useEffect(() => {
    queue.set(active && { engine: active.engine, stretches: active.stretches, playhead, ahead: (playing ? AHEAD_S.playing : AHEAD_S.paused) * seq.fps, idle, resting: exporting || !front || (!playing && !stands), playing: playing ? { at: () => api.getState().frame, fps: seq.fps } : null, still: stillKey === null ? null : { frame: playhead, key: stillKey } });
  }, [queue, active, playing, api, playhead, stillKey, seq.fps, idle, exporting, front, stands]);
  useEffect(() => {
    if (playing) queue.retry();
  }, [queue, playing]);

  // Home's picture of the project: this one, once it has stood a moment. Leaving or closing then waits for nothing.
  const stood = stillKey === null ? undefined : queue.stills.get(stillKey);
  useEffect(() => {
    if (!stood || !client.keepPicture) return;
    const stop = new AbortController();
    const timer = setTimeout(() => void client.keepPicture!(project.id, stood, frame, stop.signal).catch(() => {}), KEEP_AFTER_MS);
    return () => {
      clearTimeout(timer);
      stop.abort();
    };
  }, [client, project.id, stood]); // eslint-disable-line react-hooks/exhaustive-deps

  const picture = useMemo(() => (active ? withPrepared(seq, project.media, active.stretches, queue.ready) : { seq, media: project.media }), [active, seq, project.media, queue, drawn]);
  const retry = useCallback(() => queue.retry(), [queue]);
  if (!active || frame >= total) return { ...picture, still: null, last: null, holding: false, whole: false, missing: null, retry };

  const here = active.plan.engineOnly(frame, frame + 1) ? active.stretches.find((s) => s.from <= frame && frame < s.to) : undefined;
  const prepared = !!active.stretches.find((s) => s.from <= frame && frame < s.to && queue.ready.has(s.key));
  const exact = stillKey === null ? undefined : queue.stills.get(stillKey);
  // Until this frame is drawn: what the viewer draws itself when that is right, else the last engine frame.
  const last = [...queue.stills].filter(([key]) => !stale.current.has(key)).at(-1)?.[1] ?? null;
  const still = exact ?? (here && !prepared ? last : null);
  const failed = here && (queue.failed.get(here.key) ?? (stillKey === null ? undefined : queue.failed.get(stillKey)));
  const holding = playing && !!here && !prepared;
  return { ...picture, still, last, holding, whole: prepared || still !== null || holding, missing: !here || prepared || exact ? null : failed ? failed : exporting && playing ? "exporting" : !front && playing ? "away" : "preparing", retry };
}
