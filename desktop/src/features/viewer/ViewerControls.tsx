import { useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { ArrowLeft, ChevronLeft, ChevronRight, Maximize2, Minimize2, Pause, Play, Volume2, VolumeX } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { formatCompact, formatTimecode } from "../../domain/time";
import type { Frames, MediaAsset } from "../../domain/types";
import { useEditorApi, type SourcePreview } from "../../state/store";
import { formatSeconds } from "../timeline/editMath";
import { sourceRange } from "./playback";
import { addFromSource, markAt } from "./sourceMarks";
import styles from "./Viewer.module.css";

/** Over the picture while the viewer is on Source: the file's name and the way back. */
export function SourceHeader({ name, frame, fps }: { name: string; frame: Frames; fps: number }) {
  const api = useEditorApi();
  return (
    <div className={styles.sourceHeader}>
      <span className={styles.tag}>Source</span>
      <span className={styles.sourceName}>{name}</span>
      <span className={styles.flex} />
      <button type="button" className={styles.back} onClick={() => api.getState().backToTimeline()}>
        <ArrowLeft size={14} aria-hidden /> Back to timeline · {formatCompact(frame, fps)}
      </button>
    </div>
  );
}

/** The control bar: play and step, the position, mute and expand. */
export function ControlBar({
  source,
  current,
  total,
  fps,
  playing,
  expanded,
  muted,
  onForward,
  onMute,
}: {
  /** The Source being shown, null on the timeline. */
  source: SourcePreview | null;
  current: Frames;
  total: Frames;
  fps: number;
  playing: boolean;
  expanded: boolean;
  muted: boolean;
  /** Play always runs forwards: before it starts, whatever J left is undone. */
  onForward: () => void;
  onMute: () => void;
}) {
  const api = useEditorApi();
  return (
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
            onForward();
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
        max={source ? Math.max(0, total - 1) : total}
        fps={fps}
        total={total}
        label={source ? "Source position" : "Playhead"}
        onSeek={(f) => api.getState().seek(f)}
        {...(source
          ? {
              marks: {
                markIn: source.markIn,
                markOut: source.markOut,
                onChange: (edge: "in" | "out", f: Frames) => markAt(api.getState(), edge, f),
              },
            }
          : {})}
      />
      <IconButton label="Mute preview" aria-pressed={muted} className={styles.wellIcon} onClick={onMute}>
        {muted ? <VolumeX size={18} /> : <Volume2 size={18} />}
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
  );
}

/** Under the control bar on Source: mark the range, read it, and add it at the timeline playhead. */
export function SourceRangeBar({ source, asset, frame, fps }: { source: SourcePreview; asset: MediaAsset; frame: Frames; fps: number }) {
  const api = useEditorApi();
  const range = sourceRange(source.markIn, source.markOut, asset.duration);
  return (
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
      <Button variant="primary" compact onClick={() => void addFromSource(api.getState())}>
        Add {formatSeconds(range.end - range.start, fps)} at {formatCompact(frame, fps)}
      </Button>
    </div>
  );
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
