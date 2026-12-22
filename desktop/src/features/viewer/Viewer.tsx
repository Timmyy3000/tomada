import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useReducer, useRef, useState, useSyncExternalStore, type CSSProperties, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { ArrowLeft, ChevronLeft, ChevronRight, Maximize2, Minimize2, MonitorX, Music, Pause, Play, Volume2, VolumeX } from "lucide-react";
import { plainError } from "../../adapter/engine/errors";
import { Button, IconButton } from "../../components/Button";
import { clipEnd, sequenceDuration } from "../../domain/edits";
import { formatCompact, formatTimecode } from "../../domain/time";
import type { Clip, Effect, Frames, MediaAsset, Project, Sequence } from "../../domain/types";
import { keyframesOf, placedAt, radiusTarget, valueAt, withTrack } from "../../domain/properties";

const SCALE = { property: "scale" } as const;
import { useEditor, useEditorApi, type EditorState, type EditorStore } from "../../state/store";
import { blurOf, effectsOf } from "../../domain/effects";
import { cutOf, dissolveAt, spanOf } from "../../domain/transitions";
import type { StoreApi } from "zustand";
import { formatSeconds } from "../timeline/editMath";
import { trace, tracing } from "./trace";
import { LOOKAHEAD_SETTLE_MS, assignElements, continues, isCut, jumpedVoices, LIP_TOLERANCE_FRAMES, MAX_LAYERS, mediaErrorMessage, nextPictures, nextVoices, picturesAt, sameMapping, withDissolve, seekTime, shouldSeek, shownOf, sourceRange, STANDBY_PICTURES, STANDBY_VOICES, type Layer, type Shown } from "./playback";
import { levelAt, masterAmp, MAX_VOICES, MIX_RATE, mixAt, type Voice } from "../../domain/mix";
import { onOutputChange, outputEpoch, resumeMix, setLevel, setMasterLevel } from "./mixer";
import { usePlayableUrl } from "./playableUrl";
import { usePlayWatch } from "./usePlayWatch";
import { LayerPicker } from "./LayerPicker";
import { isPrepared, useEnginePicture } from "./useEnginePicture";
import { useLivePicture } from "../../live/useLivePicture";
import { useScheduledAudio, useScheduledRoute, type AudioDriver } from "./useScheduledAudio";

/** Debug build for the 0046 gate (VITE_PCM_CAPTURE=1): the capture controls. Compiled out otherwise. */
const CaptureControls = import.meta.env.VITE_PCM_CAPTURE === "1" ? lazy(() => import("./capture/CaptureControls")) : null;
import { errorVerdict, MEDIA_ERR_SRC_NOT_SUPPORTED, metadataVerdict, reachable, reportUnplayable, unplayableOf, useUnplayable } from "../../adapter/playability";
import { posterCache } from "../media/posters";
import { peaksCache } from "../media/peaks";
import styles from "./Viewer.module.css";
import { CaptionOverlay } from "../captions/CaptionOverlay";

const isTyping = (el: EventTarget | null) =>
  el instanceof HTMLElement && (el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName));

/**
 * Add the Source's marked range (the whole file without marks) at the timeline playhead: Add, or `,` (0045).
 * Starts from V1 / A1 and takes the nearest free track, creating one if needed: never stacks. A refusal is said
 * in the action status, like every other edit (decision 0037).
 */
async function addFromSource(s: EditorStore) {
  const asset = s.playTarget === "source" && s.source ? s.project?.media.find((m) => m.id === s.source!.assetId) : undefined;
  if (!asset || !s.source) return;
  const range = sourceRange(s.source.markIn, s.source.markOut, asset.duration);
  if (await s.insertMedia(asset.id, { start: s.frame, sourceIn: range.start, duration: range.end - range.start })) s.backToTimeline();
}

export function Viewer() {
  const project = useEditor((s) => s.project);
  if (!project) return null;
  return <ViewerBody project={project} />;
}

/**
 * Drives the playhead from a wall clock while playing. External seeks during
 * playback rebase the clock; reaching the end stops playback there.
 */
/** Paint is about one display frame after the rAF callback that draws it (ms). */
const PAINT_AHEAD_MS = 1000 / 60;

/**
 * Runs the playhead while playing. Returns whether the scheduled sound of this start has been heard yet, and whether
 * it is held in an underrun's gap.
 */
function usePlaybackClock(api: StoreApi<EditorStore>, direction: 1 | -1, audio: RefObject<AudioDriver | null>): { heard: boolean; stalled: boolean } {
  const playing = useEditor((s) => s.playing);
  const target = useEditor((s) => s.playTarget);
  // State, not a read at render: a seek, an edit or a live refresh during play starts the sound again on a tick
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
      // Scheduled sound: the picture follows the samples at the speaker. A new driver (Play, an edit) starts on the
      // next tick, after a play from the end has gone back to the top; a seek starts it again from there.
      if (driver && (driver.fresh || cur.frame !== last)) {
        driver.fresh = false;
        driver.seek(cur.frame);
        last = cur.frame;
      }
      setHeard(!!driver?.heard(now + PAINT_AHEAD_MS));
      setStalled(!!driver?.stalled(now + PAINT_AHEAD_MS));
      if (driver?.ended(now + PAINT_AHEAD_MS)) {
        write(cur.max);
        api.getState().setPlaying(false);
        return;
      }
      if (cur.frame !== last) base = { t: now, f: cur.frame };
      const heardFrame = driver ? driver.frameAt(now + PAINT_AHEAD_MS) : null;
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
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(raf);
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
  const [previewMuted, setPreviewMuted] = useState(false);
  const [failedUrl, setFailedUrl] = useState<string | null>(null);
  /** URLs whose element errored: only those, once they load, ask their poster and waveform again. */
  const errored = useRef(new Set<string>());
  /** Picture elements: one per decoded layer, one holding the last presented picture over a late cut, and standbys that load the next top pictures before their cuts. */
  const layerItems = useRef<({ key: string; layer: ShownLayer } | undefined)[]>(Array(MAX_LAYERS + 1 + STANDBY_PICTURES).fill(undefined));
  /** The top picture whose element has presented its frame, and the last top picture that did. */
  const [presented, setPresented] = useState<string | null>(null);
  /** The same, set at once: a hold cleared before paint (a standby ready at its cut) is no missed deadline. */
  const presentedNow = useRef<string | null>(null);
  /** The top picture's key at the last render, and who waits for it to present (scheduled sound's first window). */
  const topKeyNow = useRef<string | null>(null);
  const primedWaiters = useRef<(() => void)[]>([]);
  const markPresented = useCallback((key: string) => {
    presentedNow.current = key;
    setPresented(key);
    primedWaiters.current.splice(0).forEach((r) => r());
  }, []);
  const lastPresented = useRef<ShownLayer | null>(null);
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
  const scheduled = useScheduledRoute(api, project, isSource);
  /** Settles once the top picture at the playhead has presented: the first window waits for it (at most 300 ms). */
  const primed = useCallback(() => {
    if (!topKeyNow.current || presentedNow.current === topKeyNow.current) return Promise.resolve();
    return new Promise<void>((resolve) => {
      primedWaiters.current.push(resolve);
      setTimeout(resolve, 300);
    });
  }, []);
  const audioDriver = useScheduledAudio(api, project, forward && scheduled, previewMuted, primed, scheduled, frame);
  const { heard: soundHeard, stalled } = usePlaybackClock(api, reverse ? -1 : 1, audioDriver);
  // Scheduled sound starts a little after Play, a seek or an edit (the picture's priming, the first window, the output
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
  const prepared = useEnginePicture(project, frame, forward, theEngines && !live.covers);
  const engine = live.covers ? { ...prepared, still: null, holding: false, whole: true, missing: null } : prepared;

  // A dissolve (17C) draws `to` over `from` at its weight; a picked one previews before it is applied.
  const dissolve = isSource ? null : dissolveAt(seq, frame, transitionPreview);
  const previewCut = transitionPreview && cutOf(seq, transitionPreview.from, transitionPreview.to);
  // What to show and hear. Layers bottom first, as the engine composites them; preview decodes the top few.
  // Not drawn yet while playing: the last picture that was right stands, whichever came last: a prepared one, or the
  // paused frame. Before there is one, what is on screen stays: it never goes black. Sound plays on.
  if ((!forward && engine.still) || lastRight.current?.of !== project.id) lastRight.current = null;
  const onScreen = lastPresented.current;
  const layers: ShownLayer[] = live.covers
    ? []
    : engine.holding
    ? lastRight.current
      ? [lastRight.current.layer]
      : !engine.still && onScreen && onTimeline(onScreen) && seq.clips.some((c) => c.id === onScreen.clip.id)
        ? [onScreen]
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
  // Never black at a cut: until the new top picture has presented a frame, the last one that did stays under it,
  // paused on its frame. A cut whose picture isn't ready by then has missed its deadline (traced).
  // ponytail: holds for as long as the new picture takes; one that never loads keeps the old frame under its message.
  const topKey = picture?.asset.kind === "video" ? keyOf(picture) : null;
  topKeyNow.current = topKey;
  // A gap forgets it: its element was released, and the picture after a gap comes in over black, as the export has it.
  if (!topKey) lastPresented.current = null;
  else if (presented === topKey) {
    lastPresented.current = picture;
    if (playing && !isSource && !engine.holding && picture && ((onTimeline(picture) && isPrepared(picture.clip)) || layers.length === 1)) lastRight.current = { of: project.id, layer: picture };
  }
  const prior = lastPresented.current;
  // Paused on footage that hasn't loaded, the picture before stays over it: a scrub never flashes black.
  const loading = !forward && !engine.still && !!engine.last && !!topKey && presented !== topKey;
  const onTop = engine.still ?? (!forward && topKey && presented !== topKey ? engine.last : null);
  // Never one the new top carries straight on from (a razor joint): that element is the new top's, handed over.
  const held = forward && topKey && presented !== topKey && prior && !shownKeys.includes(keyOf(prior)) && !continues(shownOf(prior), shownOf(picture)) ? prior : null;
  useEffect(() => {
    if (held && presentedNow.current !== topKey) trace("deadlineMiss", null, { clip: topKey, held: keyOf(held), frame });
    // Once per late cut, not every frame it stays late.
  }, [held && keyOf(held), topKey]);
  const wanted = [...shownLayers, ...(held ? [held] : []), ...next].map(keyed);
  layerItems.current = assignElements(layerItems.current, wanted, (t) => shownOf(t.layer));
  const layerSlots = layerItems.current.map((t) => t?.layer);
  // What to hear: every heard sound at the engine's level, each in its own sound element for its whole clip, so a
  // picture cut never hands a sound between elements. The sounds starting next load in standby elements before they
  // start. Only a source file previewed on its own plays its sound through its picture.
  const timelineMix = isSource ? null : mixAt(seq, project.media, frame);
  const carried = isSource && sourceAsset.kind !== "audio" && sourceAsset.hasAudio;
  // A sound a slow frame stepped over plays from its start for its length, after the jump: late, never silently dropped.
  const from = lastFrame.current;
  lastFrame.current = frame;
  if (!forward || !timelineMix) caught.current = [];
  else {
    const fresh = from === null ? [] : jumpedVoices(seq, project.media, from, frame).filter((v) => !caught.current.some((c) => c.voice.clip.id === v.clip.id));
    caught.current = [...caught.current, ...fresh.map((voice) => ({ voice, at: frame }))].filter((c) => frame < c.at + c.voice.clip.duration);
  }
  // At the level the clip has at the point it plays now (fades, ramps, ducking), not at its first sample.
  const late: SlotVoice[] = caught.current.map(({ voice, at }) => {
    const f = voice.clip.start + frame - at;
    return { ...voice, key: voice.clip.id, time: (voice.clip.sourceIn + frame - at) / fps, gain: levelAt(seq, voice.clip, (Math.ceil((f / fps) * MIX_RATE) + 0.5) / MIX_RATE) };
  });
  const heard: SlotVoice[] = scheduled
    ? []
    : timelineMix
    ? [...timelineMix.voices.map((v) => ({ ...v, key: v.clip.id })), ...late]
    : isSource && sourceAsset.kind === "audio"
      ? [{ key: `source:${sourceAsset.id}`, asset: sourceAsset, time: source.frame / fps, gain: 1 }]
      : [];
  const upcoming: SlotVoice[] = ahead !== null && timelineMix && !scheduled ? nextVoices(seq, project.media, ahead, total, timelineMix.voices).map((v) => ({ ...v, key: v.clip.id, standby: true })) : [];
  // Heard first: paused, a sound the playhead moved into since it settled is in both, and plays as the heard one.
  soundItems.current = assignElements(soundItems.current, [...heard, ...upcoming], shownOf);
  const slots = soundItems.current;
  const dropped = scheduled ? 0 : (timelineMix?.dropped ?? 0);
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
  const notAllowed = !isSource && !!engine.missing && typeof engine.missing === "object" && engine.missing.code === "effect_not_allowed";
  const drawn = notAllowed || !isSource && (engine.whole || engine.missing === "preparing" || engine.missing === "exporting" || engine.missing === "away");
  const cantShow = !drawn && pictureProblem && pictureProblem.part !== "sound" ? { asset: pictureVideo!, problem: pictureProblem } : null;
  const soundProblem = slots
    .map((v) => (v && !v.standby ? { asset: v.asset, problem: unplayableOf(v.asset) } : undefined))
    .find((p): p is { asset: MediaAsset; problem: NonNullable<ReturnType<typeof unplayableOf>> } => !!p?.problem);
  const cantHear = pictureProblem?.part === "sound" && carried ? { asset: pictureVideo!, problem: pictureProblem } : (soundProblem ?? null);
  const onElementError = (el: HTMLMediaElement, asset: MediaAsset | undefined, url: string | undefined, element: "picture" | "sound") => {
    if (url) errored.current.add(url);
    const code = el.error?.code;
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
    posterCache.retry(url);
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

  const seek = (f: Frames) => api.getState().seek(f);

  const add = () => addFromSource(api.getState());

  const empty = !isSource && total === 0;
  const range = isSource ? sourceRange(source.markIn, source.markOut, sourceAsset.duration) : null;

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
      onPointerDown={(e) => {
        if (e.target === e.currentTarget || (e.target as HTMLElement).dataset.stage) rootRef.current?.focus();
      }}
    >
      {isSource ? (
        <div className={styles.sourceHeader}>
          <span className={styles.tag}>Source</span>
          <span className={styles.sourceName}>{sourceAsset.name}</span>
          <span className={styles.flex} />
          <button type="button" className={styles.back} onClick={() => api.getState().backToTimeline()}>
            <ArrowLeft size={14} aria-hidden /> Back to timeline · {formatCompact(frame, fps)}
          </button>
        </div>
      ) : null}

      <div className={styles.stage} data-stage="1">
        {!isSource && <span className={styles.tag + " " + styles.floatTag}>{motionLabel && previewLabel === motionLabel ? motionLabel : previewLabel ? `Preview · ${previewLabel}` : previewCut ? "Preview · Dissolve" : "Timeline"}</span>}
        {!isSource && engine.missing && !notAllowed && (
          <span className={`${styles.tag} ${styles.preparing}`} role="status" title={typeof engine.missing === "string" ? undefined : engine.missing.message}>
            {engine.missing === "preparing" ? "Preparing preview…" : engine.missing === "exporting" ? "Preview waits for the export" : engine.missing === "away" ? "Preview waits until you're back in Tomada" : "This part couldn't be drawn for the preview"}
          </span>
        )}
        {!isSource && loading && !engine.missing && (
          <span className={`${styles.tag} ${styles.preparing}`} role="status">
            Loading the picture…
          </span>
        )}
        {!isSource && previewCut && (
          <Button
            compact
            className={styles.playPreview}
            onClick={() => {
              // A second ahead of the dissolve, so it is seen coming in; it stops where the dissolve ends.
              const span = spanOf(previewCut, transitionPreview!);
              api.getState().seek(Math.max(0, span.start - fps));
              previewStop.current = span.end;
              api.getState().setPlaying(true);
            }}
          >
            <Play size={14} aria-hidden /> Play preview
          </Button>
        )}
        {!isSource && motionClip && (
          <Button
            compact
            className={styles.playPreview}
            onClick={() => {
              api.getState().seek(motionClip.start + motion.keys[0]!.at);
              previewStop.current = motionClip.start + motion.keys.at(-1)!.at;
              api.getState().setPlaying(true);
            }}
          >
            <Play size={14} aria-hidden /> Play preview
          </Button>
        )}
        {CaptureControls && scheduled && (
          <Suspense fallback={null}>
            <CaptureControls />
          </Suspense>
        )}
        <div className={styles.frame} data-gap={!picture || undefined} style={{ "--frame-ar": seq.frame.width / seq.frame.height } as CSSProperties}>
          {layerSlots.map((l, i) => (
            <PictureLayer
              key={`${epoch}:${i}`}
              layer={l}
              z={l ? shownLayers.indexOf(l) : 0}
              standby={!!l && !shownLayers.includes(l) && l !== held}
              held={!!l && l === held}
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
          {onTop && !isSource && !(engine.holding && lastRight.current) && <img className={styles.still} src={onTop} alt="" />}
          {live.canvas}
          {!isSource && !playing && !notAllowed && <LayerPicker key={project.id} project={project} frame={frame} drawn={live.covers ? live.here : engine.missing === null} />}
          {!isSource && !engine.whole && <CaptionOverlay seq={seq} frame={frame} />}
          {isSource && sourceAsset.kind === "audio" && (
            <div className={styles.placeholder}>
              <Music size={32} aria-hidden />
              <span>{sourceAsset.name}</span>
            </div>
          )}
          {notAllowed && <AllowEffects projectId={project.id} onAllowed={() => (engine.retry(), live.retry())} />}
          {empty && <div className={styles.placeholder}>Nothing on the timeline yet</div>}
          {failedAsset && !cantShow && !drawn && (
            <div className={styles.placeholder} role="status">
              {mediaErrorMessage(failedAsset)}
            </div>
          )}
          {cantShow && (
            <div className={styles.placeholder} role="status" data-unplayable={cantShow.problem.part}>
              <MonitorX size={28} aria-hidden />
              <strong className={styles.cantTitle}>Can't preview this file here</strong>
              <span>
                {cantShow.asset.name}: {cantShow.problem.reason}
              </span>
              {/* The engine plays it on the timeline; only the file on its own can't be shown. */}
              <span>{isSource && api.getState().client.enginePicture ? "It still plays on the timeline and in exports." : cantShow.problem.fix}</span>
            </div>
          )}
          {!cantShow && !engine.whole && hiddenLayers > 0 && (
            <div className={styles.cantHear} role="status" data-layers-hidden={hiddenLayers}>
              <span>
                Preview shows the top {MAX_LAYERS} picture layers here. {hiddenLayers} more {hiddenLayers === 1 ? "is" : "are"} in the export.
              </span>
            </div>
          )}
          {!cantShow && !cantHear && !hiddenLayers && dropped > 0 && (
            <div className={styles.cantHear} role="status">
              <Volume2 size={14} aria-hidden />
              <span>
                Preview plays the {MAX_VOICES} loudest sounds here. {dropped} more {dropped === 1 ? "is" : "are"} in the export.
              </span>
            </div>
          )}
          {!cantShow && cantHear && (
            <div className={styles.cantHear} role="status" data-unplayable="sound" title={`${cantHear.problem.reason} ${cantHear.problem.fix}`}>
              <VolumeX size={14} aria-hidden />
              <span>No sound in preview: {cantHear.asset.name}. {cantHear.problem.reason}</span>
            </div>
          )}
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
            onError={(el, asset) => onElementError(el, asset, asset?.url, "sound")}
            onLoaded={(asset) => loaded(asset?.url)}
          />
          );
        })}
      </div>

      <div className={styles.strip}>
        <div className={styles.transport}>
          <IconButton label="Previous frame" title="Previous frame  ←" aria-keyshortcuts="ArrowLeft" className={styles.wellIcon} onClick={() => api.getState().step(-1)}>
            <ChevronLeft size={18} />
          </IconButton>
          <IconButton
            label={playing ? "Pause" : "Play"}
            title={playing ? "Pause  Space" : "Play  Space"}
            aria-keyshortcuts="Space"
            className={styles.play}
            disabled={total <= 0}
            onClick={() => {
              setReverse(false);
              api.getState().togglePlay();
            }}
          >
            {playing ? <Pause size={18} /> : <Play size={18} />}
          </IconButton>
          <IconButton label="Next frame" title="Next frame  →" aria-keyshortcuts="ArrowRight" className={styles.wellIcon} onClick={() => api.getState().step(1)}>
            <ChevronRight size={18} />
          </IconButton>
        </div>
        <span className={styles.time}>
          {formatCompact(current, fps)} <span className={styles.muted}>/ {formatCompact(total, fps)}</span>
        </span>
        <Scrub
          value={current}
          max={isSource ? Math.max(0, total - 1) : total}
          fps={fps}
          total={total}
          label={isSource ? "Source position" : "Playhead"}
          onSeek={seek}
          {...(isSource
            ? {
                marks: {
                  markIn: source.markIn,
                  markOut: source.markOut,
                  onChange: (edge: "in" | "out", f: Frames) => markAt(api.getState(), edge, f),
                },
              }
            : {})}
        />
        <IconButton label="Mute preview" aria-pressed={previewMuted} className={styles.wellIcon} onClick={() => setPreviewMuted((m) => !m)}>
          {previewMuted ? <VolumeX size={18} /> : <Volume2 size={18} />}
        </IconButton>
        <IconButton
          label="Expand viewer"
          title={expanded ? "Exit expanded viewer  Esc" : "Expand viewer  F"}
          aria-pressed={expanded}
          aria-keyshortcuts="F"
          className={styles.wellIcon}
          onClick={() => api.getState().setExpanded(!expanded)}
        >
          {expanded ? <Minimize2 size={18} /> : <Maximize2 size={18} />}
        </IconButton>
      </div>

      {isSource && range && (
        <div className={styles.readout}>
          <button type="button" className={styles.mark} aria-keyshortcuts="I" onClick={() => markAt(api.getState(), "in", source.frame)}>
            Mark start <kbd className={styles.kbd}>I</kbd>
          </button>
          <button type="button" className={styles.mark} aria-keyshortcuts="O" onClick={() => markAt(api.getState(), "out", source.frame)}>
            Mark end <kbd className={styles.kbd}>O</kbd>
          </button>
          <span className={styles.rangeText} aria-live="polite">
            Start {formatCompact(range.start, fps)} · End {formatCompact(range.end, fps)} ·{" "}
            <span className={styles.strong}>
              {formatSeconds(range.end - range.start, fps)} selected{source.markIn === null && source.markOut === null ? " (whole file)" : ""}
            </span>
          </span>
          <span className={styles.flex} />
          <Button variant="primary" compact onClick={() => void add()}>
            Add {formatSeconds(range.end - range.start, fps)} at {formatCompact(frame, fps)}
          </Button>
        </div>
      )}
    </div>
  );
}

/** Effect files that came with the project run only once the person using this computer says so. */
function AllowEffects({ projectId, onAllowed }: { projectId: string; onAllowed: () => void }) {
  const api = useEditorApi();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const allow = async () => {
    setBusy(true);
    setFailed(null);
    try {
      await api.getState().client.allowEffects?.(projectId);
      onAllowed();
    } catch (e) {
      setFailed(plainError(e).text);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className={styles.placeholder} role="status" data-effects-blocked>
      <strong className={styles.cantTitle}>This project uses effects made on another computer</strong>
      <span>Effects are small programs that draw on the picture. They can't open files or use the internet. Allow them if you trust where this project came from.</span>
      <Button compact disabled={busy} onClick={() => void allow()}>
        Allow effects
      </Button>
      {failed && <span role="alert">{failed}</span>}
    </div>
  );
}

/** A picture the viewer shows: a timeline clip's layer, or the source file on its own (whole, fitted). */
type ShownLayer = Layer | { asset: MediaAsset; time: number };
const onTimeline = (l: ShownLayer | null | undefined): l is Layer => !!l && "clip" in l;

/** Where a layer draws on the frame, as percentages of it: the engine's placement (domain/properties). */
function layerStyle(layer: ShownLayer, seq: Sequence, frame: Frames, z: number, standby: boolean, held: boolean, preview: EffectPreview, fade = 1, motion: MotionPreview = null): CSSProperties {
  if (!onTimeline(layer)) return { zIndex: held ? -1 : z };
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
    zIndex: standby || held ? -1 : z,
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
  /** The last picture that presented, kept paused on its frame under a cut whose picture isn't ready yet. */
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
  onError: (el: HTMLMediaElement, asset: MediaAsset | undefined, url: string | undefined) => void;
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
  useLayoutEffect(() => {
    if (ref.current) setLevel(ref.current, carriesSound ? 1 : 0);
  }, [carriesSound]);
  usePlayWatch(ref, video, url, forward, "picture", carriesSound);
  const placed = onTimeline(layer);
  const className = placed ? styles.layer : styles.video;
  const preview = useEditor((s) => s.effectPreview);
  const motion = useEditor((s) => s.motionPreview);
  const style = layer ? layerStyle(layer, seq, frame, z, standby, held, preview, fade, motion) : undefined;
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
      {layer?.asset.kind === "image" && layer.asset.url && <img className={className} style={style} src={layer.asset.url} alt="" />}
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
  onError,
  onLoaded,
}: {
  voice: SlotVoice | undefined;
  /** The shown picture of this same file and mapping, whose clock this sound follows (lip sync). */
  lead?: (() => HTMLVideoElement | null) | undefined;
  fps: number;
  forward: boolean;
  muted: boolean;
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
  useLayoutEffect(() => {
    if (ref.current) setLevel(ref.current, gain, track);
  }, [gain, track]);
  return <audio ref={ref} src={url} crossOrigin="anonymous" preload="auto" onError={(e) => onError(e.currentTarget, voice?.asset)} onLoadedData={() => onLoaded(voice?.asset)} data-standby={voice?.standby || undefined} data-voice={voice?.key} aria-hidden />;
}

/** Set an in or out mark; a mark that would invert the range clears the other one. */
function markAt(s: EditorStore, edge: "in" | "out", f: Frames) {
  const src = s.source;
  if (!src) return;
  if (edge === "in") s.setSource({ markIn: f, ...(src.markOut !== null && src.markOut <= f ? { markOut: null } : {}) });
  else s.setSource({ markOut: f, ...(src.markIn !== null && src.markIn >= f ? { markIn: null } : {}) });
}

function Scrub({
  value,
  max,
  total,
  fps,
  label,
  onSeek,
  marks,
}: {
  value: Frames;
  max: Frames;
  total: Frames;
  fps: number;
  label: string;
  onSeek: (f: Frames) => void;
  marks?: { markIn: Frames | null; markOut: Frames | null; onChange: (edge: "in" | "out", f: Frames) => void };
}) {
  const trackRef = useRef<HTMLDivElement>(null);
  const [hover, setHover] = useState<Frames | null>(null);
  const pct = (f: Frames) => (max > 0 ? (Math.min(Math.max(f, 0), max) / max) * 100 : 0);
  const frameAt = (clientX: number) => {
    const r = trackRef.current?.getBoundingClientRect();
    if (!r || r.width <= 0) return value;
    return Math.round(Math.min(Math.max((clientX - r.left) / r.width, 0), 1) * max);
  };
  const drag = (apply: (f: Frames) => void) => (e: ReactPointerEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const el = e.currentTarget;
    el.setPointerCapture?.(e.pointerId);
    apply(frameAt(e.clientX));
    const move = (ev: PointerEvent) => apply(frameAt(ev.clientX));
    const up = () => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };
  const onKey = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const step: Record<string, Frames> = { ArrowLeft: -1, ArrowDown: -1, ArrowRight: 1, ArrowUp: 1, PageDown: -fps, PageUp: fps };
    let next: Frames | null = null;
    if (e.key in step) next = value + step[e.key]!;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = max;
    if (next === null) return;
    e.preventDefault();
    e.stopPropagation();
    onSeek(Math.min(Math.max(next, 0), max));
  };
  const range = marks && (marks.markIn !== null || marks.markOut !== null) ? sourceRange(marks.markIn, marks.markOut, max + 1) : null;

  return (
    <div
      className={styles.scrub}
      onPointerMove={(e) => setHover(frameAt(e.clientX))}
      onPointerLeave={() => setHover(null)}
    >
      <div
        ref={trackRef}
        className={styles.scrubTrack}
        role="slider"
        tabIndex={0}
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={max}
        aria-valuenow={value}
        aria-valuetext={`${formatCompact(value, fps)} of ${formatCompact(total, fps)}`}
        onKeyDown={onKey}
        onPointerDown={drag(onSeek)}
      >
        <div className={styles.rail} />
        <div className={styles.played} style={{ width: `${pct(value)}%` }} />
        {range && <div className={styles.band} style={{ left: `${pct(range.start)}%`, width: `${pct(range.end) - pct(range.start)}%` }} />}
        <div className={styles.head} style={{ left: `${pct(value)}%` }} />
      </div>
      {marks && marks.markIn !== null && (
        <span
          className={styles.handle}
          style={{ left: `${pct(marks.markIn)}%` }}
          title="Drag the start mark"
          aria-hidden
          onPointerDown={drag((f) => marks.onChange("in", f))}
        />
      )}
      {marks && marks.markOut !== null && (
        <span
          className={styles.handle}
          style={{ left: `${pct(marks.markOut)}%` }}
          title="Drag the end mark"
          aria-hidden
          onPointerDown={drag((f) => marks.onChange("out", f))}
        />
      )}
      {hover !== null && (
        <span className={styles.hoverTime} style={{ left: `${pct(hover)}%` }} aria-hidden>
          {formatTimecode(hover, fps)} <span className={styles.muted}>/ {formatTimecode(total, fps)}</span>
        </span>
      )}
    </div>
  );
}
