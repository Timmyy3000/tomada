import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { ArrowLeft, ChevronLeft, ChevronRight, Maximize2, Minimize2, Music, Pause, Play, Volume2, VolumeX } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { sequenceDuration } from "../../domain/edits";
import { formatCompact, formatTimecode } from "../../domain/time";
import type { Frames, MediaAsset, Project } from "../../domain/types";
import { useEditor, useEditorApi, type EditorStore } from "../../state/store";
import type { StoreApi } from "zustand";
import { formatSeconds, insertOps } from "../timeline/editMath";
import { isCut, mediaErrorMessage, pictureAt, shouldSeek, soundAt, sourceRange, type Shown } from "./playback";
import { usePlayableUrl } from "./playableUrl";
import { DECK_SIZE, loadOf, planDeck, upcoming, type Load } from "./deck";
import { measureCutGap, measurePlayStart } from "./perfMarks";
import styles from "./Viewer.module.css";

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
function usePlaybackClock(api: StoreApi<EditorStore>, direction: 1 | -1) {
  const playing = useEditor((s) => s.playing);
  const target = useEditor((s) => s.playTarget);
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
      if (cur.frame !== last) base = { t: now, f: cur.frame };
      const next = base.f + direction * Math.floor(((now - base.t) / 1000) * cur.fps);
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
    return () => cancelAnimationFrame(raf);
  }, [api, playing, target, direction]);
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

const HAVE_METADATA = 1;
const HAVE_CURRENT_DATA = 2;
/** Closer than this (seconds) counts as already there: well under one frame at 60 fps. */
const SEEK_EPSILON = 0.01;
/** Longest the outgoing frame is held while the incoming clip loads; after that the incoming slot shows whatever it has. */
const HOLD_MAX_MS = 1500;

/**
 * Keeps a media element on its target: seeks when paused or drifting, plays when playing.
 * Without a url the element is paused, muted and unloaded, so nothing it held stays audible.
 */
function useMediaSync(
  ref: RefObject<HTMLMediaElement | null>,
  url: string | undefined,
  /** Media time to sit at, or undefined to leave the element where it is (a parked slot). */
  time: number | undefined,
  playing: boolean,
  muted: boolean,
  /** What is being shown. A source jump (not a plain split joint) always seeks, even within the drift tolerance. */
  shown: Shown | undefined,
) {
  const last = useRef(shown);
  /** The latest wanted media time, for the one re-seek once metadata arrives. */
  const target = useRef(time);
  target.current = time;
  /** Whether the element should be playing right now; a late play() resolve checks it. */
  const wanted = useRef(false);
  useEffect(() => {
    const el = ref.current;
    if (!el || !url || time === undefined) return;
    const cut = isCut(last.current, shown);
    last.current = shown;
    // Loaded but nothing seekable (a server that ignores Range): seeking would only restart
    // the file every frame. Leave it; the metadata handler below covers the not-yet-loaded case.
    if (el.readyState >= HAVE_METADATA && el.seekable.length === 0) return;
    // Already there: a seek would only throw away the decoded frame and decode it again.
    if (Math.abs(el.currentTime - time) <= SEEK_EPSILON) return;
    try {
      if (shouldSeek(cut, playing, el.currentTime, time)) el.currentTime = time;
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
        const t = target.current;
        if (t !== undefined && Math.abs(el.currentTime - t) > SEEK_EPSILON) el.currentTime = t;
      } catch {
        /* not seekable */
      }
    };
    el.addEventListener("loadedmetadata", onMetadata);
    return () => el.removeEventListener("loadedmetadata", onMetadata);
  }, [ref, url]);
  // Layout effect: mute lands in the same commit as a source switch, before anything can be heard.
  useLayoutEffect(() => {
    if (ref.current) ref.current.muted = muted || !url;
  }, [ref, muted, url]);
  useEffect(() => {
    const el = ref.current;
    wanted.current = playing && !!url;
    if (!el) return;
    if (!url) {
      last.current = undefined;
      if (el.hasAttribute("src")) unload(el);
      return;
    }
    if (!playing) {
      el.pause();
      return;
    }
    const started = el.play();
    // A play() that resolves after a pause, a gap or an unmount must not leave the element running.
    started?.then(
      () => {
        if (!wanted.current) el.pause();
      },
      () => {},
    );
  }, [ref, url, playing]);
  // Pause on unmount. Not unload: React set `src` as a prop and would not set it again after a StrictMode remount.
  useEffect(() => {
    const el = ref.current;
    return () => {
      wanted.current = false;
      el?.pause();
    };
  }, [ref]);
}

/**
 * Slot bookkeeping for one deck. The plan is recomputed every render from the last one
 * (idempotent, so a repeated render gives the same answer); `visible` holds the outgoing
 * slot on screen until the incoming one has decoded a frame at its target.
 */
function useDeck(cur: Load | null, next: Load | null) {
  const slotsRef = useRef<(Load | null)[]>(Array.from({ length: DECK_SIZE }, () => null));
  const heldRef = useRef<number | null>(null);
  const [ready, setReadyState] = useState<(string | null)[]>(() => Array.from({ length: DECK_SIZE }, () => null));
  const [forced, setForced] = useState<string | null>(null);
  const plan = planDeck(slotsRef.current, cur, next, heldRef.current);
  slotsRef.current = plan.slots;
  const a = plan.active;
  const activeKey = a === null ? null : plan.slots[a]!.key;
  const held = heldRef.current;
  let visible: number | null = null;
  if (a !== null) {
    const isReady = ready[a] === activeKey || forced === activeKey;
    visible = isReady || held === null || held === a || !plan.slots[held] ? a : held;
  }
  heldRef.current = visible;
  // Never hold forever: a file that won't decode still has to give way (its error shows on top).
  const holding = a !== null && visible !== a;
  useEffect(() => {
    if (!holding || !activeKey) return;
    const t = setTimeout(() => setForced(activeKey), HOLD_MAX_MS);
    return () => clearTimeout(t);
  }, [holding, activeKey]);
  const setReady = useCallback((i: number, key: string | null) => setReadyState((r) => (r[i] === key ? r : r.map((k, j) => (j === i ? key : k)))), []);
  return { slots: plan.slots, active: a, standby: plan.standby, visible, activeKey, setReady };
}

interface SlotProps {
  kind: "video" | "audio";
  index: number;
  load: Load | null;
  /** Neither playing what is under the playhead nor waiting for the next cut: left where it stopped. */
  parked: boolean;
  playing: boolean;
  muted: boolean;
  visible: boolean;
  active: boolean;
  setReady: (i: number, key: string | null) => void;
  elRef?: (i: number, el: HTMLMediaElement | null) => void;
  onError: (assetUrl: string) => void;
  onLoaded: (assetUrl: string) => void;
}

/** One pooled media element. Never unmounted while the viewer lives; it is shown by opacity, so no swap clears to black. */
function MediaSlot({ kind, index, load, parked, playing, muted, visible, active, setReady, elRef, onError, onLoaded }: SlotProps) {
  const ref = useRef<HTMLMediaElement | null>(null);
  const url = usePlayableUrl(load?.assetUrl);
  // A parked slot is not moved: the outgoing slot, held on screen, keeps its last frame.
  useMediaSync(ref, url, parked ? undefined : (load?.time ?? 0), playing, muted, load?.shown);
  const key = url && load ? load.key : null;
  // Declared after useMediaSync so a seek it just started already counts as "seeking".
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const check = () => setReady(index, key && el.readyState >= HAVE_CURRENT_DATA && !el.seeking ? key : null);
    check();
    const events = ["loadeddata", "canplay", "seeking", "seeked", "emptied"];
    for (const e of events) el.addEventListener(e, check);
    return () => {
      for (const e of events) el.removeEventListener(e, check);
    };
  }, [index, key, load?.time, setReady]);
  const common = {
    ref: (el: HTMLMediaElement | null) => {
      ref.current = el;
      elRef?.(index, el);
    },
    src: url,
    preload: "auto",
    "data-slot": index,
    "data-active": active || undefined,
    "data-visible": visible || undefined,
    "aria-hidden": true,
    onError: () => {
      if (!load) return;
      onError(load.assetUrl);
      // A failed slot can never present a frame; stop holding the previous one for it.
      if (key) setReady(index, key);
    },
    onLoadedData: () => load && onLoaded(load.assetUrl),
  } as const;
  return kind === "video" ? <video {...common} className={styles.video + " " + styles.slot} playsInline /> : <audio {...common} />;
}

function ViewerBody({ project }: { project: Project }) {
  const api = useEditorApi();
  const playTarget = useEditor((s) => s.playTarget);
  const frame = useEditor((s) => s.frame);
  const playing = useEditor((s) => s.playing);
  const source = useEditor((s) => s.source);
  const expanded = useEditor((s) => s.expanded);
  const [reverse, setReverse] = useState(false);
  const [previewMuted, setPreviewMuted] = useState(false);
  const [failedUrl, setFailedUrl] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const videoEls = useRef<(HTMLMediaElement | null)[]>([]);
  const rootRef = useRef<HTMLDivElement>(null);

  usePlaybackClock(api, reverse ? -1 : 1);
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

  // What to show and hear.
  const picture = isSource
    ? sourceAsset.kind === "audio"
      ? null
      : { asset: sourceAsset, time: source.frame / fps }
    : pictureAt(seq, project.media, frame);
  const sound = isSource
    ? { pictureAudible: sourceAsset.hasAudio, extra: sourceAsset.kind === "audio" ? { asset: sourceAsset, time: source.frame / fps } : null }
    : soundAt(seq, project.media, frame, picture && "clip" in picture ? picture : null);
  // Two decks of pooled elements: what plays now, and the next clip loaded and pre-seeked before its cut.
  const ahead = isSource ? { picture: null, sound: null } : upcoming(seq, project.media, frame, total);
  const pics = useDeck(picture?.asset.kind === "video" ? loadOf(picture) : null, loadOf(ahead.picture));
  const snds = useDeck(loadOf(sound.extra), loadOf(ahead.sound));
  const pictureMuted = previewMuted || reverse || !sound.pictureAudible;
  const onSlotError = useCallback((u: string) => setFailedUrl(u), []);
  const onSlotLoaded = useCallback((u: string) => setFailedUrl((f) => (f === u ? null : f)), []);
  const setVideoEl = useCallback((i: number, el: HTMLMediaElement | null) => {
    videoEls.current[i] = el;
  }, []);

  // Perf trace: play pressed → first new frame presented, and a cut → the incoming frame on screen.
  const activeVideo = () => (pics.visible === null ? null : (videoEls.current[pics.visible] as HTMLVideoElement | null));
  useEffect(() => {
    if (!forward) return;
    const el = activeVideo();
    return el ? measurePlayStart(el, performance.now()) : undefined;
    // Only a press of play starts this measure, not a cut while playing.
  }, [forward]);
  const cutAt = useRef<number | null>(null);
  const lastActiveKey = useRef(pics.activeKey);
  useLayoutEffect(() => {
    if (lastActiveKey.current && pics.activeKey && pics.activeKey !== lastActiveKey.current) cutAt.current ??= performance.now();
    lastActiveKey.current = pics.activeKey;
    if (cutAt.current !== null && pics.visible !== null && pics.visible === pics.active) {
      const start = cutAt.current;
      cutAt.current = null;
      return measureCutGap(start);
    }
  }, [pics.activeKey, pics.visible, pics.active]);

  const failedAsset: MediaAsset | undefined = [picture?.asset, sound.extra?.asset].find((a) => a?.url && a.url === failedUrl);

  // Viewer-wide keys (not while typing): F expand, J/K/L shuttle, I/O marks on Source.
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

  const add = async () => {
    const s = api.getState();
    if (!s.project || !sourceAsset || !source) return;
    const range = sourceRange(source.markIn, source.markOut, sourceAsset.duration);
    const duration = range.end - range.start;
    const at = s.frame;
    // Starts from V1 / A1 and takes the nearest free track, creating one if needed: never stacks.
    const result = insertOps(s.project.sequence, sourceAsset, at, range.start, duration);
    if (!result.ok) {
      setNotice(result.reason);
      return;
    }
    await s.edit(result.op, `Added ${sourceAsset.name} at ${formatCompact(at, fps)}`);
    s.backToTimeline();
    s.selectClips(result.clipIds);
  };

  const empty = !isSource && seq.clips.length === 0;
  const range = isSource ? sourceRange(source.markIn, source.markOut, sourceAsset.duration) : null;

  return (
    <div
      ref={rootRef}
      className={styles.root}
      data-expanded={expanded || undefined}
      tabIndex={0}
      aria-label={isSource ? `Source viewer, ${sourceAsset.name}` : "Timeline viewer"}
      aria-keyshortcuts="ArrowLeft ArrowRight J K L F"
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
        {!isSource && <span className={styles.tag + " " + styles.floatTag}>Timeline</span>}
        <div className={styles.frame} data-gap={!picture || undefined}>
          {pics.slots.map((load, i) => (
            <MediaSlot
              key={i}
              kind="video"
              index={i}
              load={load}
              parked={i !== pics.active && i !== pics.standby}
              playing={forward && i === pics.active}
              muted={pictureMuted || i !== pics.active}
              visible={i === pics.visible}
              active={i === pics.active}
              setReady={pics.setReady}
              elRef={setVideoEl}
              onError={onSlotError}
              onLoaded={onSlotLoaded}
            />
          ))}
          {picture?.asset.kind === "image" && picture.asset.url && <img className={styles.video} src={picture.asset.url} alt="" />}
          {isSource && sourceAsset.kind === "audio" && (
            <div className={styles.placeholder}>
              <Music size={32} aria-hidden />
              <span>{sourceAsset.name}</span>
            </div>
          )}
          {empty && <div className={styles.placeholder}>Nothing on the timeline yet</div>}
          {failedAsset && (
            <div className={styles.placeholder} role="status">
              {mediaErrorMessage(failedAsset)}
            </div>
          )}
        </div>
        {snds.slots.map((load, i) => (
          <MediaSlot
            key={i}
            kind="audio"
            index={i}
            load={load}
            parked={i !== snds.active && i !== snds.standby}
            playing={forward && i === snds.active}
            muted={previewMuted || reverse || i !== snds.active}
            visible={false}
            active={i === snds.active}
            setReady={snds.setReady}
            onError={onSlotError}
            onLoaded={onSlotLoaded}
          />
        ))}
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
          {notice && <span className={styles.notice} role="status">{notice}</span>}
          <Button variant="primary" compact onClick={() => void add()}>
            Add {formatSeconds(range.end - range.start, fps)} at {formatCompact(frame, fps)}
          </Button>
        </div>
      )}
    </div>
  );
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
