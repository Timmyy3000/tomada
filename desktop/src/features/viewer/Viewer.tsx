import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useReducer, useRef, useState, useSyncExternalStore, type CSSProperties, type KeyboardEvent as ReactKeyboardEvent, type RefObject } from "react";
import { clipEnd, sequenceDuration } from "../../domain/edits";
import type { Clip, Effect, Frames, MediaAsset, Project, Sequence } from "../../domain/types";
import { keyframesOf, placedAt, radiusTarget, valueAt, withTrack } from "../../domain/properties";

const SCALE = { property: "scale" } as const;
import { useEditor, useEditorApi, type EditorState, type EditorStore } from "../../state/store";
import { blurOf, effectsOf } from "../../domain/effects";
import { cutOf, dissolveAt } from "../../domain/transitions";
import type { StoreApi } from "zustand";
import { heardHere, placeHere } from "../scenes/HearFilm";
import { trace, tracing } from "./trace";
import { LOOKAHEAD_SETTLE_MS, assignElements, continues, isCut, jumpedVoices, LIP_TOLERANCE_FRAMES, MAX_LAYERS, nextPictures, nextVoices, picturesAt, sameMapping, withDissolve, seekTime, shouldSeek, shownOf, STANDBY_PICTURES, STANDBY_VOICES, type Layer, type Shown } from "./playback";
import { heardByEngine, levelAt, masterAmp, MAX_VOICES, MIX_RATE, mixAt, type Voice } from "../../domain/mix";
import { onOutputChange, outputEpoch, resumeMix, setLevel, setMasterLevel } from "./mixer";
import { usePlayableUrl } from "./playableUrl";
import { usePlayWatch } from "./usePlayWatch";
import { LayerPicker } from "./LayerPicker";
import { isPrepared, useEnginePicture } from "./useEnginePicture";
import { useLivePicture } from "../../live/useLivePicture";
import { standsStill, usePictureLog } from "./usePictureLog";
import { note } from "../../adapter/host/note";
import { PAINT_AHEAD_MS, useBeside, useScheduledAudio, useScheduledRoute, type AudioDriver } from "./useScheduledAudio";

/** Debug build for the 0046 gate (VITE_PCM_CAPTURE=1): the capture controls. Compiled out otherwise. */
const CaptureControls = import.meta.env.VITE_PCM_CAPTURE === "1" ? lazy(() => import("./capture/CaptureControls")) : null;
import { errorVerdict, MEDIA_ERR_SRC_NOT_SUPPORTED, metadataVerdict, reachable, reportUnplayable, unplayableOf, useUnplayable } from "../../adapter/playability";
import { retryPoster } from "../media/posters";
import { peaksCache } from "../media/peaks";
import { cancelFrame, nextFrame } from "../../app/clock";
import { usePreview, type Says } from "../preview/store";
import styles from "./Viewer.module.css";
import { CaptionOverlay } from "../captions/CaptionOverlay";
import { leaveField } from "../../app/spaceKey";
import { ControlBar, SourceHeader, SourceRangeBar } from "./ViewerControls";
import { FrameMessages, StageLabels } from "./ViewerMessages";
import { addFromSource, markAt } from "./sourceMarks";
import { ReviewCanvas, ReviewStrip } from "../review/ReviewViewer";
import { useReview } from "../review/store";

/** How long after a prepared video says it has a frame the picture before it still lies under it. */
const ARRIVES_MS = 250;

const isTyping = (el: EventTarget | null) =>
  el instanceof HTMLElement && (el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName));

export function Viewer() {
  const project = useEditor((s) => s.project);
  if (!project) return null;
  return <ViewerBody project={project} />;
}

/**
 * Drives the playhead from a wall clock while playing. External seeks during
 * playback rebase the clock; reaching the end stops playback there.
 */
/**
 * Runs the playhead while playing. Returns whether the scheduled sound of this start has been heard yet, and whether
 * it is held in an underrun's gap.
 */
function usePlaybackClock(api: StoreApi<EditorStore>, direction: 1 | -1, audio: RefObject<AudioDriver | null>): { heard: boolean; stalled: boolean } {
  const playing = useEditor((s) => s.playing);
  const target = useEditor((s) => s.playTarget);
  // State, not a read at render: a seek during play starts the sound again on a tick
  // that may not move the playhead, and the pictures must hold again until it is heard.
  const [heard, setHeard] = useState(false);
  const [stalled, setStalled] = useState(false);
  useEffect(() => {
    if (!playing) return;
    const read = () => {
      const s = api.getState();
      if (s.playTarget === "source" && s.source) {
        const asset = s.project?.media.find((m) => m.id === s.source?.assetId);
        return { frame: s.source.frame, max: Math.max(0, (asset?.duration ?? 1) - 1), fps: s.project?.sequence.fps ?? 30 };
      }
      const seq = s.project?.sequence;
      return { frame: s.frame, max: seq ? sequenceDuration(seq) : 0, fps: seq?.fps ?? 30 };
    };
    const write = (f: Frames) => {
      const s = api.getState();
      if (s.playTarget === "source") s.setSource({ frame: f });
      else api.setState({ frame: f });
    };
    const start = read();
    if (start.max <= 0) {
      api.getState().setPlaying(false);
      return;
    }
    // Play from the end starts again from the top.
    if (direction > 0 && start.frame >= start.max) write(0);
    if (direction < 0 && start.frame <= 0) {
      api.getState().setPlaying(false);
      return;
    }
    let base = { t: performance.now(), f: read().frame };
    let last = base.f;
    let raf = 0;
    const tick = (now: number) => {
      const cur = read();
      const driver = direction > 0 ? audio.current : null;
      // Scheduled sound: the picture follows the samples at the speaker. A new driver (Play) starts on the
      // next tick, after a play from the end has gone back to the top; a seek starts it again from there.
      if (driver && (driver.fresh || cur.frame !== last)) {
        driver.fresh = false;
        driver.seek(cur.frame);
        last = cur.frame;
      }
      setHeard(!!driver?.heard(now + PAINT_AHEAD_MS));
      setStalled(!!driver?.stalled(now + PAINT_AHEAD_MS));
      if (cur.frame !== last) base = { t: now, f: cur.frame };
      const at = driver ? driver.frameAt(now + PAINT_AHEAD_MS) : null;
      // Where the sound changed over from the page to the engine, the two clocks can round to neighbouring frames.
      const heardFrame = at === cur.frame - 1 ? cur.frame : at;
      // A busy page gets a frame stamped before this start: no time has passed yet, never less than none.
      const next = heardFrame ?? base.f + direction * Math.floor((Math.max(0, now - base.t) / 1000) * cur.fps);
      if (direction > 0 && next >= cur.max) {
        write(cur.max);
        api.getState().setPlaying(false);
        return;
      }
      if (direction < 0 && next <= 0) {
        write(0);
        api.getState().setPlaying(false);
        return;
      }
      if (next !== cur.frame) write(next);
      last = next;
      raf = nextFrame(tick);
    };
    raf = nextFrame(tick);
    return () => {
      cancelFrame(raf);
      setHeard(false);
      setStalled(false);
    };
  }, [api, playing, target, direction, audio]);
  return { heard, stalled };
}

/**
 * Stops a media element and drops its resource. Removing the `src` attribute
 * alone does not stop an element that already loaded a file: it keeps playing
 * (and stays audible) from its old resource until `load()` resets it.
 */
export function unload(el: HTMLMediaElement) {
  el.pause();
  el.removeAttribute("src");
  el.load();
}

/**
 * Keeps a media element on the playhead: seeks when paused or drifting, plays when playing.
 * Without a url the element is paused, muted and unloaded, so nothing it held stays audible.
 */
const HAVE_METADATA = 1;
const HAVE_CURRENT_DATA = 2;
/** After a lip-sync seek, the next correction waits this long, so a seek that lands late is never chased (ms). */
const LIP_COOLDOWN_MS = 500;
/** A sound's end is set this many seconds before it comes: some playhead frames, so one late frame doesn't miss it. */
const END_AHEAD_S = 0.15;
/** The most a heard sound's rate is moved to catch up with its picture (lip sync): 1 ± this. */
const LIP_NUDGE = 0.1;
/** Rate change per second of drift, up to LIP_NUDGE: 150 ms behind plays 7.5% fast. */
const LIP_NUDGE_PER_S = 0.5;
/** Closer than this (seconds) counts as already there: well under one frame at 60 fps. */
const SEEK_EPSILON = 0.01;

/** Catch-up: wait this long after a picture starts, then measure its offset over this many frames (ms, frames). */
const CATCH_UP_SETTLE_MS = 500;
const CATCH_UP_SAMPLES = 10;
/** The catch-up rate is 1 ± this; one that would take longer than CATCH_UP_MAX_MS is left alone and traced. */
const CATCH_UP_RATE = 0.1;
const CATCH_UP_MAX_MS = 1000;

interface CatchUpRun {
  since: number;
  samples: number[];
  done: boolean;
  /** Puts the rate back after `ms`; cancelled when the run ends. */
  end: (ms: number) => void;
}

/**
 * Scheduled route (L21): a picture can run a steady offset from the sound from its start (the element's own start
 * latency: vB -63 ms on the talking head), inside the drift tolerance, so nothing corrects it. Once per start, after
 * it settles, the offset is measured and, past one frame, played off at 1 ± CATCH_UP_RATE for offset / rate seconds.
 * Never a seek: a seek while playing lands 0.3-0.5 s late on these files. The element is muted here, so the rate
 * never touches what is heard.
 */
export function useCatchUp(ref: RefObject<HTMLVideoElement | null>, time: number, active: boolean, key: string | null, fps: number) {
  const run = useRef<CatchUpRun | null>(null);
  // A start: Play, a seek or an edit (the sound gate closes and opens again), or another clip in this element.
  useEffect(() => {
    if (!active) return;
    const el = ref.current;
    let timer: ReturnType<typeof setTimeout> | undefined;
    run.current = {
      since: performance.now(),
      samples: [],
      done: false,
      end: (ms) => {
        timer = setTimeout(() => {
          if (el) el.playbackRate = 1;
        }, ms);
      },
    };
    return () => {
      clearTimeout(timer);
      run.current = null;
      if (el && el.playbackRate !== 1) el.playbackRate = 1;
    };
  }, [ref, active, key]);
  useEffect(() => {
    const r = run.current;
    const el = ref.current;
    if (!active || !r || r.done || !el || el.paused || el.seeking) return;
    if (performance.now() - r.since < CATCH_UP_SETTLE_MS) return;
    // The playhead is a whole frame; the element's time runs on within it, half a frame ahead on average.
    r.samples.push(el.currentTime - time - 0.5 / fps);
    if (r.samples.length < CATCH_UP_SAMPLES) return;
    r.done = true;
    const offset = [...r.samples].sort((a, b) => a - b)[CATCH_UP_SAMPLES >> 1]!;
    if (Math.abs(offset) <= 1 / fps) return;
    const ms = Math.round((Math.abs(offset) / CATCH_UP_RATE) * 1000);
    if (ms > CATCH_UP_MAX_MS) {
      trace("catchUpSkipped", el, { offset });
      return;
    }
    trace("catchUp", el, { offset, ms });
    el.playbackRate = offset < 0 ? 1 + CATCH_UP_RATE : 1 - CATCH_UP_RATE;
    r.end(ms);
  }, [ref, active, time, fps]);
}

function useMediaSync(
  ref: RefObject<HTMLMediaElement | null>,
  url: string | undefined,
  time: number,
  playing: boolean,
  muted: boolean,
  /** What is being shown. A source jump (not a plain split joint) always seeks, even within the drift tolerance. */
  shown: Shown | undefined,
  /**
   * Playing, but held a moment (an underrun): paused where it is. Still playing for the seek rule, so it is never
   * seeked back to the held frame (a decode restart of 0.3-0.5 s on sparse keyframes, for a gap of a few frames).
   */
  hold = false,
) {
  const last = useRef(shown);
  /** The latest wanted media time, for the one re-seek once metadata arrives. */
  const target = useRef(time);
  target.current = time;
  /** Whether the element should be playing right now; a late play() resolve checks it. */
  const wanted = useRef(false);
  useEffect(() => {
    const el = ref.current;
    if (!el || !url) return;
    const cut = isCut(last.current, shown);
    last.current = shown;
    // Loaded but nothing seekable (a server that ignores Range): seeking would only restart
    // the file every frame. Leave it; the metadata handler below covers the not-yet-loaded case.
    if (el.readyState >= HAVE_METADATA && el.seekable.length === 0) return;
    try {
      if (shouldSeek(cut, playing, el.currentTime, time, el.seeking)) {
        trace("seek", el, { from: el.currentTime, to: time, cut });
        el.currentTime = seekTime(time);
      }
    } catch {
      /* not seekable yet */
    }
  }, [ref, url, time, playing, shown]);
  // A seek made before metadata loaded can be dropped, and a paused playhead never asks again.
  // Seek once when the new source's metadata arrives: one try per load, never a retry loop.
  useEffect(() => {
    const el = ref.current;
    if (!el || !url) return;
    const onMetadata = () => {
      try {
        if (Math.abs(el.currentTime - target.current) > SEEK_EPSILON) {
          trace("seek", el, { from: el.currentTime, to: target.current, metadata: true });
          el.currentTime = seekTime(target.current);
        }
      } catch {
        /* not seekable */
      }
    };
    // Traces (off unless enabled): where each seek landed, and the first frame a picture presents after it.
    const onSeeked = () => {
      if (!tracing()) return;
      trace("seeked", el, { at: el.currentTime });
      (el as HTMLVideoElement).requestVideoFrameCallback?.((_, meta) => trace("presented", el, { pts: meta.mediaTime }));
    };
    el.addEventListener("loadedmetadata", onMetadata);
    el.addEventListener("seeked", onSeeked);
    return () => {
      el.removeEventListener("loadedmetadata", onMetadata);
      el.removeEventListener("seeked", onSeeked);
    };
  }, [ref, url]);
  // Layout effect: mute lands in the same commit as a source switch, before anything can be heard.
  useLayoutEffect(() => {
    if (ref.current) ref.current.muted = muted || !url;
  }, [ref, muted, url]);
  useEffect(() => {
    const el = ref.current;
    wanted.current = playing && !hold && !!url;
    if (!el) return;
    if (!url) {
      last.current = undefined;
      unload(el);
      return;
    }
    if (!playing || hold) {
      el.pause();
      return;
    }
    trace("play", el, { at: el.currentTime });
    const started = el.play();
    // A play() that resolves after a pause, a gap or an unmount must not leave the element running.
    started?.then(
      () => {
        trace("playing", el, { at: el.currentTime });
        if (!wanted.current) el.pause();
      },
      () => {},
    );
  }, [ref, url, playing, hold]);
  // Pause on unmount. Not unload: React set `src` as a prop and would not set it again after a StrictMode remount.
  useEffect(() => {
    const el = ref.current;
    return () => {
      wanted.current = false;
      el?.pause();
    };
  }, [ref]);
}

function ViewerBody({ project }: { project: Project }) {
  const api = useEditorApi();
  const playTarget = useEditor((s) => s.playTarget);
  const frame = useEditor((s) => s.frame);
  const playing = useEditor((s) => s.playing);
  const source = useEditor((s) => s.source);
  const expanded = useEditor((s) => s.expanded);
  const review = useReview((s) => s.on);
  const motion = useEditor((s) => s.motionPreview);
  const motionClip = motion && project.sequence.clips.find((c) => c.id === motion.clipId);
  // A motion preset shows the Scale it draws at the playhead, as the frame does (60298).
  const motionLabel = motionClip && `${motion.label} · ${Math.round(valueAt(withTrack(motionClip, SCALE, motion.keys), SCALE, frame))}%`;
  const previewLabel = useEditor((s) => s.effectPreview?.label) ?? motionLabel;
  const transitionPreview = useEditor((s) => s.transitionPreview);
  /** Where Play preview stops: the end of the dissolve it plays. Any other stop or start forgets it. */
  const previewStop = useRef<Frames | null>(null);
  useEffect(() => {
    const stop = previewStop.current;
    if (stop === null) return;
    if (!playing) previewStop.current = null;
    else if (frame >= stop) {
      previewStop.current = null;
      api.getState().setPlaying(false);
      api.getState().seek(stop);
    }
  }, [frame, playing, api]);
  const [reverse, setReverse] = useState(false);
  const previewMuted = usePreview((s) => s.muted);
  const [failedUrl, setFailedUrl] = useState<string | null>(null);
  /** URLs whose element errored: only those, once they load, ask their poster and waveform again. */
  const errored = useRef(new Set<string>());
  /** Picture elements: one per decoded layer, as many holding the last pictures over a late cut, and standbys that load the next top pictures before their cuts. */
  const layerItems = useRef<({ key: string; layer: ShownLayer } | undefined)[]>(Array(2 * MAX_LAYERS + STANDBY_PICTURES).fill(undefined));
  /**
   * The shown layers whose elements have presented a frame. All of them count: a logo is there at once, and without the
   * photo under it the picture is black. A ref, so that a hold cleared before paint (a standby ready at its cut) is no
   * missed deadline.
   */
  const presented = useRef(new Set<string>());
  const [, presentedOne] = useReducer((n: number) => n + 1, 0);
  // A video says it has a frame a little before that is on screen: only then what it replaces may go.
  const [arrived, setArrived] = useState<string | null>(null);
  /** The engine's still that has loaded. */
  const [stillHere, setStillHere] = useState<string | null>(null);
  /** The shown pictures' keys at the last render, and who waits for them to present (scheduled sound's first window). */
  const keysNow = useRef<string[]>([]);
  const primedWaiters = useRef<(() => void)[]>([]);
  const markPresented = useCallback((key: string) => {
    if (presented.current.has(key)) return;
    presented.current.add(key);
    presentedOne();
    if (keysNow.current.every((k) => presented.current.has(k))) primedWaiters.current.splice(0).forEach((r) => r());
  }, []);
  const lastPresented = useRef<ShownLayer[]>([]);
  const lastRight = useRef<{ of: string; layer: ShownLayer } | null>(null);
  /*
   * The output device changed and the audio context was replaced (mixer reopen). Elements joined to the old context
   * stay silent, so every pooled element is made again (keyed by the epoch), and a play in progress stops (the
   * playhead keeps where sound stopped) and starts again on the new context.
   */
  const epoch = useSyncExternalStore(onOutputChange, outputEpoch);
  useEffect(
    () =>
      onOutputChange(() => {
        trace("device", null, {});
        if (!api.getState().playing) return;
        api.getState().setPlaying(false);
        setTimeout(() => api.getState().setPlaying(true), 0);
      }),
    [api],
  );
  /** Sound elements: one per heard sound, and standbys that load the next sounds before they start. */
  const soundItems = useRef<(SlotVoice | undefined)[]>(Array(MAX_VOICES + STANDBY_VOICES).fill(undefined));
  const rootRef = useRef<HTMLDivElement>(null);
  /** The playhead frame last rendered, and sounds a frame jump stepped over, each with the frame it was caught at. */
  const lastFrame = useRef<Frames | null>(null);
  const caught = useRef<{ voice: Voice; at: Frames }[]>([]);

  useEffect(() => {
    if (!playing) setReverse(false);
  }, [playing]);

  const seq = project.sequence;
  const fps = seq.fps;
  const sourceAsset = playTarget === "source" && source ? project.media.find((m) => m.id === source.assetId) : undefined;
  const isSource = !!sourceAsset && !!source;
  const total = isSource ? sourceAsset.duration : sequenceDuration(seq);
  const current = isSource ? source.frame : frame;
  const forward = playing && !reverse;
  // Scheduled preview sound (0046, behind a switch): the engine mixes the timeline, decided before Play.
  // In a scene with "Hear the film" on, the film is heard and nothing of the scene by itself.
  const film = useEditor(heardHere);
  const canHearFilm = useEditor((s) => placeHere(s) !== null);
  const byEngine = useScheduledRoute(api, project, isSource, forward, film, canHearFilm);
  const beside = useBeside(forward && !isSource, byEngine);
  const scheduled = byEngine && !beside;
  /** Settles once the pictures at the playhead have presented: the first window waits for it (at most 300 ms). */
  const primed = useCallback(() => {
    if (keysNow.current.every((k) => presented.current.has(k))) return Promise.resolve();
    return new Promise<void>((resolve) => {
      primedWaiters.current.push(resolve);
      setTimeout(resolve, 300);
    });
  }, []);
  const audioDriver = useScheduledAudio(api, project, forward && byEngine, previewMuted, primed, byEngine || canHearFilm, frame, film, beside);
  const { heard: soundHeard, stalled } = usePlaybackClock(api, reverse ? -1 : 1, audioDriver);
  // Scheduled sound starts a little after Play or a seek (the picture's priming, the first window, the output
  // latency) and the playhead holds its frame until it is heard. Pictures start with it: started at once, a picture on
  // screen ran that far ahead for the whole clip, inside the drift tolerance (the skyline's steady +160 ms).
  const sounding = !scheduled || soundHeard;
  // A file that failed is tried again on the next play: it may have been put back. Before the media sync
  // below, so its play() lands on the reloaded element.
  useEffect(() => {
    if (!forward) return;
    setFailedUrl(null);
    rootRef.current?.querySelectorAll<HTMLMediaElement>("video, audio").forEach((el) => el.error && el.load());
  }, [forward]);

  // Where the standby elements look ahead from: the playhead while playing, and paused, where it last settled. While a
  // paused playhead moves, the last place stands, so stepping or scrubbing never restarts a load it still needs.
  const settledAt = useRef<Frames | null>(null);
  const [, settle] = useReducer((n: number) => n + 1, 0);
  if (forward && !isSource) settledAt.current = frame;
  useEffect(() => {
    if (playing || isSource) return;
    const t = setTimeout(() => {
      settledAt.current = frame;
      settle();
    }, LOOKAHEAD_SETTLE_MS);
    return () => clearTimeout(t);
  }, [playing, isSource, frame]);
  const ahead = isSource || (playing && !forward) ? null : settledAt.current;

  // What the viewer can't draw comes from the engine: its frame when paused, prepared stretches when playing. Not while
  // the viewer shows something the engine doesn't have: a change being tried, or a track hidden only in this app.
  const trying = useEditor((s) => !!(s.effectPreview || s.motionPreview || s.transitionPreview));
  // A track hidden only in this app (an engine that can't store it) is still in the engine's picture.
  const stored = api.getState().unsupported("layerState") === null;
  const theEngines = !isSource && !trying && (stored || !seq.tracks.some((t) => t.hidden && t.ref.startsWith("V")));
  // The live preview, where there is one, is the whole picture; the rest of this file's pictures step in without it.
  const live = useLivePicture(project, frame, forward, theEngines);
  // Backwards, as a scrub: single frames, the newest place first. Stretches are drawn ahead, not behind.
  const prepared = useEnginePicture(project, frame, forward, theEngines, live.covers);
  const engine = live.covers ? { ...prepared, still: null, holding: false, whole: true, missing: null } : prepared;
  // Paused where the live picture just went, and the engine's own is being drawn: the live one stays till then, not the
  // footage without what lies over it.
  const waiting = live.under && !engine.still && engine.missing === "preparing";
  // What was on screen before the live picture is not what was there last.
  useLayoutEffect(() => {
    if (!live.covers) return;
    presented.current.clear();
    lastRight.current = null;
    setArrived(null);
    setStillHere(null);
  }, [live.covers]);

  // A dissolve (17C) draws `to` over `from` at its weight; a picked one previews before it is applied.
  const dissolve = isSource ? null : dissolveAt(seq, frame, transitionPreview);
  const previewCut = transitionPreview && cutOf(seq, transitionPreview.from, transitionPreview.to);
  // What to show and hear. Layers bottom first, as the engine composites them; preview decodes the top few.
  // Not drawn yet while playing: the last picture that was right stands, whichever came last: a prepared one, or the
  // paused frame. Before there is one, what is on screen stays: it never goes black. Sound plays on.
  if ((!forward && engine.still) || lastRight.current?.of !== project.id) lastRight.current = null;
  const onScreen = lastPresented.current;
  const layers: ShownLayer[] = live.covers || waiting
    ? []
    : engine.holding
    ? lastRight.current
      ? [lastRight.current.layer]
      : !engine.still && onScreen.every((l) => onTimeline(l) && seq.clips.some((c) => c.id === l.clip.id))
        ? onScreen
        : []
    : isSource
    ? sourceAsset.kind === "audio"
      ? []
      : [{ asset: sourceAsset, time: source.frame / fps }]
    : withDissolve(picturesAt(engine.seq, engine.media, frame), seq, project.media, frame, dissolve);
  const shownLayers = layers.slice(-MAX_LAYERS);
  const hiddenLayers = layers.length - shownLayers.length;
  const picture = shownLayers.at(-1) ?? null;
  // An element per clip: a layer coming or going moves nothing else. The next top pictures load and seek in
  // standby elements before their cuts, so a cut shows an element that already has its frame instead of a reload.
  const keyOf = (l: ShownLayer) => (onTimeline(l) ? l.clip.id : "source");
  const keyed = (l: ShownLayer) => ({ key: keyOf(l), layer: l });
  const shownKeys = shownLayers.map(keyOf);
  const next = ahead === null ? [] : nextPictures(engine.seq, engine.media, ahead, total).filter((l) => !shownKeys.includes(keyOf(l)));
  // Never black at a cut: until each of the new pictures has presented a frame, the last ones that did stay under them,
  // paused on their frame. A cut whose picture isn't ready by then has missed its deadline (traced).
  // ponytail: holds for as long as the new picture takes; one that never loads keeps the old frame under its message.
  const topKey = picture && picture.asset.kind !== "audio" ? keyOf(picture) : null;
  // One under the top that can't come (its file is missing or broken) is not waited for.
  const pictureKeys = shownLayers.filter((l) => l.asset.kind !== "audio" && (l === picture || (!!l.asset.url && !errored.current.has(l.asset.url)))).map(keyOf);
  keysNow.current = pictureKeys;
  // An element that was used for something else since has to present anew.
  for (const key of presented.current) if (!pictureKeys.includes(key)) presented.current.delete(key);
  const whole = pictureKeys.length > 0 && pictureKeys.every((key) => presented.current.has(key));
  const these = pictureKeys.join("\n");
  useEffect(() => {
    if (!whole) return;
    const t = setTimeout(() => setArrived(these), ARRIVES_MS);
    return () => clearTimeout(t);
  }, [whole, these]);
  // A gap forgets it: its element was released, and the picture after a gap comes in over black, as the export has it.
  // A prepared picture fills the frame, so what stays under it while it arrives is never seen beside it.
  const fills = forward && !!picture && onTimeline(picture) && isPrepared(picture.clip);
  const here = whole && (!fills || arrived === these);
  if (!topKey) lastPresented.current = [];
  else if (whole) {
    if (here) lastPresented.current = shownLayers;
    if (playing && !isSource && !engine.holding && picture && ((onTimeline(picture) && isPrepared(picture.clip)) || layers.length === 1)) lastRight.current = { of: project.id, layer: picture };
  }
  const prior = lastPresented.current;
  // Paused on footage that hasn't loaded, the picture before stays over it: a scrub never flashes black.
  const loading = !forward && !engine.still && !!engine.last && !!topKey && !whole;
  const onTop = engine.still ?? (!forward && topKey && !whole ? engine.last : null);
  // Never one the new top carries straight on from (a razor joint): that element is the new top's, handed over.
  const held = forward && topKey && !here ? prior.filter((p) => !shownKeys.includes(keyOf(p)) && !shownLayers.some((l) => continues(shownOf(p), shownOf(l)))) : [];
  // The first one prepared after a still: that still.
  const under = fills && !here && !held.length ? engine.last : null;
  // Kept loaded while it isn't shown: made only when it is needed, it would come a moment late, over nothing.
  const standsBy = live.covers || isSource ? null : (onTop ?? engine.last);
  usePictureLog(live.covers ? "live" : isSource ? "source file" : onTop ? "still" : !picture ? "nothing" : onTimeline(picture) && isPrepared(picture.clip) ? "prepared part" : picture.asset.kind, playing, standsStill(forward, engine.holding, held.length > 0, whole), engine.missing);
  useEffect(() => {
    if (held.length && !keysNow.current.every((k) => presented.current.has(k))) trace("deadlineMiss", null, { clip: topKey, held: held.map(keyOf).join(), frame });
    // Once per late cut, not every frame it stays late.
  }, [held.map(keyOf).join(), topKey]);
  const wanted = [...shownLayers, ...held, ...next].map(keyed);
  layerItems.current = assignElements(layerItems.current, wanted, (t) => shownOf(t.layer));
  const layerSlots = layerItems.current.map((t) => t?.layer);
  // What to hear: every heard sound at the engine's level, each in its own sound element for its whole clip, so a
  // picture cut never hands a sound between elements. The sounds starting next load in standby elements before they
  // start. Only a source file previewed on its own plays its sound through its picture.
  // Until the engine takes over beside it (useBeside), that is the film as the page played it: as it is now, the page
  // can't play it, and would be silent till then.
  const mine = useRef<{ seq: Project["sequence"]; media: MediaAsset[] } | null>(null);
  if (!beside) mine.current = isSource || film ? null : { seq, media: project.media };
  const own = mine.current;
  const timelineMix = own && mixAt(own.seq, own.media, frame);
  const carried = isSource && sourceAsset.kind !== "audio" && sourceAsset.hasAudio;
  // A sound a slow frame stepped over plays from its start for its length, after the jump: late, never silently dropped.
  const from = lastFrame.current;
  lastFrame.current = frame;
  if (!forward || !own) caught.current = [];
  else {
    const fresh = from === null ? [] : jumpedVoices(own.seq, own.media, from, frame).filter((v) => !caught.current.some((c) => c.voice.clip.id === v.clip.id));
    caught.current = [...caught.current, ...fresh.map((voice) => ({ voice, at: frame }))].filter((c) => frame < c.at + c.voice.clip.duration);
  }
  // At the level the clip has at the point it plays now (fades, ramps, ducking), not at its first sample.
  const late: SlotVoice[] = caught.current.map(({ voice, at }) => {
    const f = voice.clip.start + frame - at;
    return { ...voice, key: voice.clip.id, time: (voice.clip.sourceIn + frame - at) / fps, gain: levelAt(own?.seq ?? seq, voice.clip, (Math.ceil((f / fps) * MIX_RATE) + 0.5) / MIX_RATE) };
  });
  const heard: SlotVoice[] = scheduled
    ? []
    : timelineMix
    ? [...timelineMix.voices.map((v) => ({ ...v, key: v.clip.id })), ...late]
    : isSource && sourceAsset.kind === "audio"
      ? [{ key: `source:${sourceAsset.id}`, asset: sourceAsset, time: source.frame / fps, gain: 1 }]
      : [];
  const upcoming: SlotVoice[] = ahead !== null && own && timelineMix && !scheduled ? nextVoices(own.seq, own.media, ahead, total, timelineMix.voices).map((v) => ({ ...v, key: v.clip.id, standby: true })) : [];
  // Heard first: paused, a sound the playhead moved into since it settled is in both, and plays as the heard one.
  soundItems.current = assignElements(soundItems.current, [...heard, ...upcoming], shownOf);
  const slots = soundItems.current;
  const dropped = scheduled ? 0 : (timelineMix?.dropped ?? 0);
  const unheard = !byEngine && !isSource && (film ? forward : heardByEngine(seq, frame));
  const silent = previewMuted || reverse;
  useEffect(() => {
    if (forward) resumeMix();
  }, [forward]);
  const master = masterAmp(seq);
  useEffect(() => setMasterLevel(master), [master]);

  // Only what is shown or heard now: a standby's failure is said when it plays, not up to 2 s before.
  const failedAsset: MediaAsset | undefined = [...shownLayers.map((l) => l.asset), ...slots.filter((v) => v && !v.standby).map((v) => v!.asset)].find((a) => a?.url && a.url === failedUrl);

  // Never a silent black viewer: what this computer can't decode is said, and remembered per file.
  const pictureVideo = picture?.asset.kind === "video" ? picture.asset : undefined;
  const pictureProblem = useUnplayable(pictureVideo);
  // The engine draws files this computer can't play, so nothing is wrong where its picture shows or is on its way.
  const asksNow = useEditor((s) => !!s.effectsAsk && s.effectsAsk.projectId === s.project?.id && s.effectsAsk.frame === s.frame);
  const notAllowed = !isSource && (asksNow || (!!engine.missing && typeof engine.missing === "object" && engine.missing.code === "effect_not_allowed"));
  const drawn = notAllowed || !isSource && (engine.whole || engine.missing === "preparing" || engine.missing === "exporting" || engine.missing === "away");
  const cantShow = !drawn && pictureProblem && pictureProblem.part !== "sound" ? { asset: pictureVideo!, problem: pictureProblem } : null;
  const soundProblem = slots
    .map((v) => (v && !v.standby ? { asset: v.asset, problem: unplayableOf(v.asset) } : undefined))
    .find((p): p is { asset: MediaAsset; problem: NonNullable<ReturnType<typeof unplayableOf>> } => !!p?.problem);
  const cantHear = pictureProblem?.part === "sound" && carried ? { asset: pictureVideo!, problem: pictureProblem } : (soundProblem ?? null);
  const onElementError = (el: HTMLMediaElement | HTMLImageElement, asset: MediaAsset | undefined, url: string | undefined, element: "picture" | "sound") => {
    if (url) errored.current.add(url);
    const code = "error" in el ? el.error?.code : undefined;
    note(`${element} element error: ${code ?? "no code"}`);
    const v = asset && errorVerdict(code, element);
    if (!v || !asset) return void (url && setFailedUrl(url));
    const report = () => reportUnplayable(asset, asset.kind === "audio" ? { ...v, part: "file" } : v);
    if (code !== MEDIA_ERR_SRC_NOT_SUPPORTED) return report();
    // Code 4 also means "couldn't open the file": a missing or unreadable file is the "may have moved" case, never a decode verdict.
    if (asset.status === "missing" || !url) return void (url && setFailedUrl(url));
    void reachable(url).then((ok) => (ok ? report() : setFailedUrl(url)));
  };

  /**
   * A file that errored plays here now: forget the failure, and let its poster and waveform try again (a moved
   * file put back). Only after an element error: a waveform that failed for its own reason (too long, can't
   * decode) isn't redone at every cut onto a file that plays.
   */
  const loaded = (url: string | undefined) => {
    if (!url || !errored.current.delete(url)) return;
    if (failedUrl === url) setFailedUrl(null);
    retryPoster(url);
    peaksCache.retry(url);
  };

  // Viewer-wide keys (not while typing): F expand, J/K/L shuttle, I/O marks and , (insert) on Source.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isTyping(e.target) || e.ctrlKey || e.metaKey || e.altKey) return;
      const s = api.getState();
      if (!s.project || s.screen !== "editor") return;
      const k = e.key.toLowerCase();
      if (k === "f") {
        e.preventDefault();
        s.setExpanded(!s.expanded);
      } else if (k === "k") {
        s.setPlaying(false);
      } else if (k === "l") {
        setReverse(false);
        s.setPlaying(true);
      } else if (k === "j") {
        setReverse(true);
        s.setPlaying(true);
      } else if ((k === "i" || k === "o") && s.playTarget === "source" && s.source) {
        e.preventDefault();
        markAt(s, k === "i" ? "in" : "out", s.source.frame);
      } else if (k === "," && !e.shiftKey && s.playTarget === "source" && s.source) {
        e.preventDefault();
        void addFromSource(s);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [api]);

  const onRootKey = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      api.getState().step(e.key === "ArrowLeft" ? -1 : 1);
    }
  };


  const empty = !isSource && total === 0;
  // The viewer's own picture is really on screen, or it has something to say instead: the live one behind it can go.
  // While it holds the last picture for want of a right one, a failure puts nothing in its place.
  const saysWhy = !engine.holding && (!!failedAsset || !!cantShow || (engine.missing !== null && typeof engine.missing === "object"));
  const loadedHere = onTop ? stillHere === onTop : topKey ? arrived === these : !waiting && !engine.holding;
  const ownHere = empty || saysWhy || loadedHere;

  // What the floating preview shows of this, and says in its place.
  const gone = !drawn ? failedAsset : undefined;
  const says = empty ? "empty" : gone ? `gone:${gone.name}` : !live.covers && engine.missing === "preparing" && !engine.still && !onScreen.length ? "drawing" : "";
  const captions = !isSource && !engine.whole;
  useEffect(() => {
    usePreview.setState({ live: live.covers, says: saysOf(says), captions });
  }, [live.covers, says, captions]);

  return (
    <div
      ref={rootRef}
      className={styles.root}
      data-expanded={expanded || undefined}
      tabIndex={0}
      aria-label={isSource ? `Source viewer, ${sourceAsset.name}` : "Timeline viewer"}
      aria-keyshortcuts="ArrowLeft ArrowRight J K L F"
      data-audio-route={isSource ? undefined : scheduled ? "scheduled" : "elements"}
      onKeyDown={onRootKey}
      onPointerDownCapture={(e) => !api.getState().picking && leaveField(e)}
      onPointerDown={(e) => {
        if (e.target === e.currentTarget || (e.target as HTMLElement).dataset.stage) rootRef.current?.focus();
      }}
    >
      {isSource && <SourceHeader name={sourceAsset.name} frame={frame} fps={fps} />}

      <div className={styles.stage} data-stage="1">
        {!isSource && (
          <StageLabels
            previewLabel={previewLabel}
            motionLabel={motionLabel || undefined}
            motion={motion}
            motionClip={motionClip || undefined}
            previewCut={previewCut}
            transitionPreview={transitionPreview}
            missing={engine.missing}
            notAllowed={notAllowed}
            loading={loading}
            fps={fps}
            onPlay={(from, until) => {
              api.getState().seek(from);
              previewStop.current = until;
              api.getState().setPlaying(true);
            }}
          />
        )}
        {CaptureControls && scheduled && (
          <Suspense fallback={null}>
            <CaptureControls />
          </Suspense>
        )}
        <div className={styles.frame} data-film-frame data-gap={!picture || undefined} style={{ "--frame-ar": seq.frame.width / seq.frame.height } as CSSProperties}>
          {layerSlots.map((l, i) => (
            <PictureLayer
              key={`${epoch}:${i}`}
              layer={l}
              z={!l ? 0 : held.includes(l) ? held.indexOf(l) - held.length : shownLayers.indexOf(l)}
              standby={!!l && !shownLayers.includes(l) && !held.includes(l)}
              held={!!l && held.includes(l)}
              onPresented={markPresented}
              seq={seq}
              frame={frame}
              fade={dissolve && onTimeline(l) && l.clip.id === dissolve.to ? dissolve.w : 1}
              forward={forward && sounding && !engine.holding && !!l && shownLayers.includes(l)}
              muted={silent || l !== picture || !carried}
              carriesSound={l === picture && carried}
              catchUp={scheduled || (onTimeline(l) && isPrepared(l.clip))}
              hold={scheduled && stalled}
              onError={(el, asset, url) => onElementError(el, asset, url, "picture")}
              onLoaded={loaded}
            />
          ))}
          {standsBy && (
            <img
              className={styles.still}
              // At once when it is called for: decoded later, there is a moment of black.
              decoding="sync"
              style={onTop && !(engine.holding && lastRight.current) ? undefined : under ? { zIndex: -1 } : { visibility: "hidden" }}
              src={standsBy}
              alt=""
              onLoad={() => setStillHere(standsBy)}
              data-under={(!onTop && !!under) || undefined}
            />
          )}
          {live.canvas(ownHere)}
          {review && !isSource && <ReviewCanvas project={project} />}
          {!review && !isSource && !playing && !notAllowed && <LayerPicker key={project.id} project={project} frame={frame} drawn={live.covers ? live.here : engine.missing === null} />}
          {captions && <CaptionOverlay seq={seq} frame={frame} />}
          <FrameMessages
            source={sourceAsset}
            trying={!isSource && trying}
            projectId={project.id}
            notAllowed={notAllowed}
            onAllowed={() => (api.setState({ effectsAsk: null }), engine.retry(), live.retry())}
            empty={empty}
            failedAsset={failedAsset}
            drawn={drawn}
            whole={engine.whole}
            cantShow={cantShow}
            cantHear={cantHear}
            hiddenLayers={hiddenLayers}
            dropped={dropped}
            unheard={unheard}
          />
        </div>
        {slots.map((v, i) => {
          const lip = v && !v.standby ? shownLayers.find((l) => onTimeline(l) && l.asset.kind === "video" && sameMapping(shownOf(l), shownOf(v))) : undefined;
          return (
          <SoundSlot
            key={`${epoch}:${i}`}
            voice={v}
            lead={lip && onTimeline(lip) ? () => rootRef.current?.querySelector<HTMLVideoElement>(`video[data-layer="${lip.clip.id}"]`) ?? null : undefined}
            fps={fps}
            forward={forward}
            muted={silent}
            goesOn={() => !!v?.clip && !!own && mixAt(own.seq, own.media, clipEnd(v.clip)).voices.some((n) => continues(shownOf(v), shownOf(n)))}
            onError={(el, asset) => onElementError(el, asset, asset?.url, "sound")}
            onLoaded={(asset) => loaded(asset?.url)}
          />
          );
        })}
      </div>

      {review && !isSource ? (
        <ReviewStrip project={project} total={total} playing={playing} muted={previewMuted} onForward={() => setReverse(false)} onMute={() => usePreview.setState({ muted: !previewMuted })} />
      ) : <ControlBar
        source={isSource ? source : null}
        current={current}
        total={total}
        fps={fps}
        playing={playing}
        expanded={expanded}
        muted={previewMuted}
        onForward={() => setReverse(false)}
        onMute={() => usePreview.setState({ muted: !previewMuted })}
        film={seq.frame}
      />}
      {isSource && <SourceRangeBar source={source} asset={sourceAsset} frame={frame} fps={fps} />}
    </div>
  );
}

/** In the floating preview's words. */
function saysOf(what: string): Says | null {
  if (what === "empty") return { title: "Nothing to watch yet", text: "The film shows here once the agent adds a first clip." };
  if (what === "drawing") return { title: "Drawing this part", text: "It plays when it’s ready." };
  return what ? { title: `${what.slice("gone:".length)} has moved`, text: "Open the editor to find it." } : null;
}

/** A picture the viewer shows: a timeline clip's layer, or the source file on its own (whole, fitted). */
type ShownLayer = Layer | { asset: MediaAsset; time: number };
const onTimeline = (l: ShownLayer | null | undefined): l is Layer => !!l && "clip" in l;

/** Where a layer draws on the frame, as percentages of it: the engine's placement (domain/properties). */
function layerStyle(layer: ShownLayer, seq: Sequence, frame: Frames, z: number, standby: boolean, preview: EffectPreview, fade = 1, motion: MotionPreview = null): CSSProperties {
  if (!onTimeline(layer)) return { zIndex: z };
  // A motion preset being tried (17E) draws with its Scale keys in place of the clip's own.
  if (motion?.clipId === layer.clip.id) layer = { ...layer, clip: withTrack(layer.clip, SCALE, motion.keys) };
  // Standby: placed where it will show, but invisible and under everything until its cut. Held: as it last
  // showed, under the late picture that replaces it.
  // Past its ends (a dissolve) it keeps the placement it has at that end.
  const at = standby ? layer.clip.start : Math.max(layer.clip.start, Math.min(frame, clipEnd(layer.clip) - 1));
  const p = placedAt(seq.frame, layer.clip, layer.asset, at);
  const pct = (v: number, of: number) => `${(v / of) * 100}%`;
  return {
    left: pct(p.left, seq.frame.width),
    top: pct(p.top, seq.frame.height),
    width: pct(p.width, seq.frame.width),
    height: pct(p.height, seq.frame.height),
    transform: p.rotation || p.scale !== 1 ? `rotate(${p.rotation}deg) scale(${p.scale})` : undefined,
    opacity: standby ? 0 : p.opacity * fade,
    zIndex: standby ? -1 : z,
    filter: blurFilter(layer.clip, seq, preview, at),
  };
}

type EffectPreview = EditorState["effectPreview"];
type MotionPreview = EditorState["motionPreview"];

/**
 * Blur as CSS: the radius is in frame pixels, so it scales with the frame box (a container, 100cqw = its width).
 * A preview (17A) or a slider being dragged shows instead of the stored stack, for its clip only.
 */
export function blurFilter(clip: Clip, seq: Sequence, preview: EffectPreview, frame = clip.start): string | undefined {
  // A keyed radius (17F) reads its keys at the frame; the static radius is used only without keys. A radius slider
  // being dragged shows its value even on a keyed blur, so the picture follows the drag and doesn't jump on release.
  const previewing = preview?.clipId === clip.id ? preview : null;
  const radiusOf = (e: Effect) =>
    previewing?.dragged !== e.id && keyframesOf(clip, radiusTarget(e.id)).length ? valueAt(clip, radiusTarget(e.id), frame) : e.radius;
  const radius = blurOf(previewing ? previewing.effects : effectsOf(clip), radiusOf);
  // The engine's kernel is a Gaussian with σ = radius / 3; CSS blur() takes σ.
  return radius > 0 ? `blur(calc(${radius / 3 / seq.frame.width} * 100cqw))` : undefined;
}

/**
 * One pooled picture element: a layer kept on the playhead, drawn where the engine draws it. On the timeline it is
 * muted and its sound clips play in the sound pool; a source file previewed on its own plays its sound here.
 */
function PictureLayer({
  layer,
  z,
  standby,
  held,
  onPresented,
  seq,
  frame,
  fade,
  forward,
  muted,
  carriesSound,
  catchUp = false,
  hold = false,
  onError,
  onLoaded,
}: {
  layer: ShownLayer | undefined;
  z: number;
  /** Loads and holds the next top picture's first frame, unseen and paused, until its cut. */
  standby: boolean;
  /** One of the last pictures that presented, kept paused on its frame under a cut whose pictures aren't all ready yet. */
  held: boolean;
  /** Called with this layer's key once it is shown and has its frame: the held picture can go. */
  onPresented: (key: string) => void;
  seq: Sequence;
  frame: Frames;
  /** A dissolve's weight on its incoming picture, 1 otherwise. */
  fade: number;
  forward: boolean;
  muted: boolean;
  /** A source file previewed on its own, playing its file's sound. */
  carriesSound: boolean;
  /** On the scheduled route, where the picture is muted and the sound is the engine's: correct a steady offset. */
  catchUp?: boolean;
  /** The scheduled sound is held in an underrun's gap: pause where it is, no seek, and go on with the sound. */
  hold?: boolean;
  onError: (el: HTMLMediaElement | HTMLImageElement, asset: MediaAsset | undefined, url: string | undefined) => void;
  onLoaded: (url: string | undefined) => void;
}) {
  const ref = useRef<HTMLVideoElement>(null);
  const video = layer?.asset.kind === "video" ? layer.asset : undefined;
  const assetUrl = video?.url;
  // What the element plays: the asset URL, or an object URL for bundled demo media in the packaged app.
  const url = usePlayableUrl(assetUrl);
  // Held: stays where it is. Asking for its last playhead time would seek it back and restart a decode.
  const time = held && ref.current ? ref.current.currentTime : (layer?.time ?? 0);
  useMediaSync(ref, url, time, forward, muted, shownOf(layer), hold);
  const key = layer ? (onTimeline(layer) ? layer.clip.id : "source") : null;
  // After a hold the picture goes on from where it paused: measured again, as a new start.
  useCatchUp(ref, time, catchUp && forward && !hold && muted && !standby && !held && !!url, key, seq.fps);
  // Before paint: a standby that already has its frame clears the hold in the same commit as its cut.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !key || standby || held || !url) return;
    const check = () => {
      if (el.readyState >= HAVE_CURRENT_DATA && !el.seeking) onPresented(key);
    };
    check();
    const events = ["loadeddata", "seeked", "playing"] as const;
    events.forEach((e) => el.addEventListener(e, check));
    return () => events.forEach((e) => el.removeEventListener(e, check));
  }, [key, standby, held, url, onPresented]);
  const imageRef = useRef<HTMLImageElement>(null);
  const image = layer?.asset.kind === "image" ? layer.asset.url : undefined;
  // One that waited hidden for its cut has loaded already, and says so no more.
  useLayoutEffect(() => {
    if (key && image && !standby && !held && imageRef.current?.complete && imageRef.current.naturalWidth > 0) onPresented(key);
  }, [key, image, standby, held, onPresented]);
  useLayoutEffect(() => {
    if (ref.current) setLevel(ref.current, carriesSound ? 1 : 0);
  }, [carriesSound]);
  usePlayWatch(ref, video, url, forward, "picture", carriesSound);
  const placed = onTimeline(layer);
  const className = placed ? styles.layer : styles.video;
  const preview = useEditor((s) => s.effectPreview);
  const motion = useEditor((s) => s.motionPreview);
  const style = layer ? layerStyle(layer, seq, frame, z, standby, preview, fade, motion) : undefined;
  return (
    <>
      <video
        ref={ref}
        className={className}
        style={style}
        src={url}
        crossOrigin="anonymous"
        hidden={!url}
        playsInline
        preload="auto"
        onError={(e) => onError(e.currentTarget, video, assetUrl)}
        onLoadedMetadata={(e) => {
          const v = video && metadataVerdict(e.currentTarget, video);
          if (v && video) reportUnplayable(video, v);
        }}
        onLoadedData={() => onLoaded(assetUrl)}
        data-standby={standby || undefined}
        data-held={held || undefined}
        data-layer={placed ? layer.clip.id : undefined}
        aria-hidden
      />
      {layer?.asset.kind === "image" && layer.asset.url && <img className={className} style={style} src={layer.asset.url} alt="" ref={imageRef} onLoad={() => {
        if (key && !standby && !held) onPresented(key);
        onLoaded(image);
      }} onError={(e) => {
        // Nothing better comes: the picture before it doesn't stand in for it.
        if (key && !standby && !held) onPresented(key);
        onError(e.currentTarget, layer.asset, image);
      }} />}
    </>
  );
}

/** A sound the pooled elements play: a clip's voice, or the source file on its own. */
interface SlotVoice {
  key: string;
  asset: MediaAsset;
  /** Seconds into the source file. */
  time: number;
  /** Linear level. */
  gain: number;
  clip?: Clip;
  /** Starts soon: loaded and seeked to its first frame, paused and silent until it does. */
  standby?: boolean;
}

/** One pooled sound element: kept on the playhead and at its voice's level, silent and unloaded when free. */
function SoundSlot({
  voice,
  lead,
  fps,
  forward,
  muted,
  goesOn,
  onError,
  onLoaded,
}: {
  voice: SlotVoice | undefined;
  /** The shown picture of this same file and mapping, whose clock this sound follows (lip sync). */
  lead?: (() => HTMLVideoElement | null) | undefined;
  fps: number;
  forward: boolean;
  muted: boolean;
  /** Whether the next piece carries straight on in this same element (a split), so nothing ends here. */
  goesOn: () => boolean;
  onError: (el: HTMLMediaElement, asset: MediaAsset | undefined) => void;
  onLoaded: (asset: MediaAsset | undefined) => void;
}) {
  const ref = useRef<HTMLAudioElement>(null);
  const lastLipSeek = useRef(-Infinity);
  /** The element was seen seeking and hasn't been heard since it landed: a lip seek now costs nothing audible. */
  const landing = useRef(false);
  /** The seek in flight is this effect's own lip seek: its landing never earns another (a sparse file lands late). */
  const ownSeek = useRef(false);
  const url = usePlayableUrl(voice?.asset.url);
  const playing = forward && !voice?.standby;
  useMediaSync(ref, url, voice?.time ?? 0, playing, muted || !!voice?.standby, shownOf(voice));
  usePlayWatch(ref, voice?.asset, url, playing, "sound");
  // Every playhead frame: follow the picture once it is presenting, never while either is seeking. A sound that is
  // being heard is never seeked to do it (on a sparse-keyframe file that seek took over a second of silence, L15):
  // its rate is nudged until it is back within tolerance. Only a sound not yet heard (paused, or just landing from
  // its own seek at a cut) is seeked to its picture.
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    if (!playing) {
      if (el.playbackRate !== 1) el.playbackRate = 1;
      return;
    }
    if (el.seeking) {
      if (!ownSeek.current) landing.current = true;
      return;
    }
    ownSeek.current = false;
    const v = lead?.();
    if (!v) {
      // No picture of this file and mapping on screen (an L-cut moved on): play at normal speed, nothing to follow.
      landing.current = false;
      if (el.playbackRate !== 1) el.playbackRate = 1;
      return;
    }
    if (v.seeking || v.paused || v.readyState < HAVE_CURRENT_DATA) return;
    const drift = v.currentTime - el.currentTime;
    if (Math.abs(drift) <= LIP_TOLERANCE_FRAMES / fps) {
      landing.current = false;
      if (el.playbackRate !== 1) el.playbackRate = 1;
      return;
    }
    if (landing.current || el.paused) {
      // One correction per LIP_COOLDOWN_MS: an audio seek that lands a little late must not re-seek every frame.
      const now = performance.now();
      if (now - lastLipSeek.current < LIP_COOLDOWN_MS) return;
      lastLipSeek.current = now;
      landing.current = false;
      ownSeek.current = true;
      trace("seek", el, { from: el.currentTime, to: v.currentTime, lip: true });
      el.currentTime = v.currentTime;
      return;
    }
    // ponytail: proportional nudge capped at LIP_NUDGE; a drift of seconds takes tens of seconds to close.
    const rate = 1 + Math.max(-LIP_NUDGE, Math.min(LIP_NUDGE, drift * LIP_NUDGE_PER_S));
    if (Math.abs(el.playbackRate - rate) > 0.005) {
      trace("nudge", el, { drift, rate });
      el.playbackRate = rate;
    }
  }, [voice?.time, playing, lead, fps]);
  const gain = voice?.gain ?? 0;
  // Through its track's bus, so the Audio mixer meters each track.
  const track = voice?.clip?.trackId;
  // Its piece ends on the sound's clock: until the page draws the cut, the element would play on into what was cut out.
  const end = voice?.clip && (voice.clip.sourceIn + voice.clip.duration) / fps;
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const left = playing && end !== undefined && !el.seeking ? end - el.currentTime : Infinity;
    setLevel(el, gain, track, left < END_AHEAD_S && !goesOn() ? left : undefined);
    // `goesOn` is made anew each time; it is asked at every playhead frame through `time`.
  }, [gain, track, voice?.key, voice?.time, playing, end]);
  return <audio ref={ref} src={url} crossOrigin="anonymous" preload="auto" onError={(e) => onError(e.currentTarget, voice?.asset)} onLoadedData={() => onLoaded(voice?.asset)} data-standby={voice?.standby || undefined} data-voice={voice?.key} aria-hidden />;
}
