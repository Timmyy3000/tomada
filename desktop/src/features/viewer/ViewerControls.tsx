import { useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { ChevronDown, Film, Gauge, Maximize, Minimize, Music, Pause, PictureInPicture2, Play, SkipBack, SkipForward, Volume2, VolumeX } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Menu, MenuItem } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { formatCompact, formatTimecode } from "../../domain/time";
import type { Frames, MediaAsset } from "../../domain/types";
import { QUALITIES, setPreviewQuality, usePreviewQuality, useUsedQuality, type Quality } from "../../live/quality";
import { useLivePreviewOn } from "../../live/setting";
import { useEditor, useEditorApi, type SourcePreview } from "../../state/store";
import { formatSeconds } from "../timeline/editMath";
import { sourceRange } from "./playback";
import { addFromSource, markAt } from "./sourceMarks";
import { HearFilm } from "../scenes/HearFilm";
import { closePreview, openPreview, usePreview } from "../preview/store";
import styles from "./Viewer.module.css";

/** The position to the frame: "0:45.18". */
const exact = (f: Frames, fps: number) => `${formatCompact(f, fps)}.${String(Math.floor(Math.max(0, f) % fps)).padStart(2, "0")}`;

/** Over the picture while the viewer is on Source: the file's name and the way back. */
export function SourceHeader({ name, frame, fps }: { name: string; frame: Frames; fps: number }) {
  const api = useEditorApi();
  const sound = useEditor((s) => s.project?.media.find((m) => m.id === s.source?.assetId)?.kind === "audio");
  const Icon = sound ? Music : Film;
  return (
    <div className={styles.sourceHeader}>
      <span className={styles.sourceName} title={name}>
        <Icon size={14} aria-hidden />
        <span>{name}</span>
      </span>
      <button type="button" className={styles.back} title={`Back to ${formatCompact(frame, fps)} in the film`} onClick={() => api.getState().backToTimeline()}>
        Back to the film
      </button>
    </div>
  );
}

const QUALITY_NAMES: Record<Quality, string> = { auto: "Auto", full: "Full", half: "Half", quarter: "Quarter" };

/** How sharp the film is while it plays. Only where the live preview draws it: anything else has one size. */
function PreviewQuality() {
  const live = useEditor((s) => !!s.client.liveEngine);
  const on = useLivePreviewOn();
  const quality = usePreviewQuality();
  const used = useUsedQuality();
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLSpanElement>(null);
  if (!live || !on) return null;
  const uses = quality === "auto" && used !== "full" ? ` (${QUALITY_NAMES[used]})` : "";
  const now = QUALITY_NAMES[quality] + uses;
  return (
    <Popover
      open={open}
      onClose={() => setOpen(false)}
      align="end"
      label="Preview quality"
      trigger={
        <Button variant="quiet" className={styles.quality} data-popover-trigger aria-haspopup="menu" aria-expanded={open} aria-label={`Preview quality: ${now}`} title="Preview quality: lower plays and scrubs faster. A paused picture is always sharp." onClick={() => setOpen(!open)}>
          <span ref={button}>
            {QUALITY_NAMES[quality]}
            {uses && <span className={styles.uses}>{uses}</span>}
          </span>
          <ChevronDown size={14} aria-hidden />
          <Gauge size={17} aria-hidden className={styles.gauge} />
        </Button>
      }
    >
      <Menu label="Preview quality">
        {(["auto", ...QUALITIES] as const).map((q) => (
          <MenuItem
            key={q}
            radio
            checked={quality === q}
            onClick={() => {
              setPreviewQuality(q);
              setOpen(false);
              // The item that had the focus is gone.
              button.current?.closest("button")?.focus();
            }}
          >
            {q === quality ? now : QUALITY_NAMES[q]}
          </MenuItem>
        ))}
      </Menu>
    </Popover>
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
  film,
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
  /** The film's size, for the shape of the floating preview. */
  film: { width: number; height: number };
}) {
  const api = useEditorApi();
  const floating = usePreview((s) => s.small !== null || s.opening);
  return (
    <>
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
      <div className={styles.strip}>
        <span className={styles.time}>
          {exact(current, fps)}
          <span className={styles.total}>/ {formatCompact(total, fps)}</span>
        </span>
        <div className={styles.transport}>
          <IconButton label="Previous frame" title="Previous frame  ←" aria-keyshortcuts="ArrowLeft" onClick={() => api.getState().step(-1)}>
            <SkipBack size={17} />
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
            {playing ? <Pause size={20} /> : <Play size={20} />}
          </IconButton>
          <IconButton label="Next frame" title="Next frame  →" aria-keyshortcuts="ArrowRight" onClick={() => api.getState().step(1)}>
            <SkipForward size={17} />
          </IconButton>
        </div>
        <div className={styles.end}>
          {!source && <PreviewQuality />}
          <IconButton label="Mute preview" aria-pressed={muted} onClick={onMute}>
            {muted ? <VolumeX size={17} /> : <Volume2 size={17} />}
          </IconButton>
          {!source && <HearFilm />}
          {!source && (
            <IconButton label="Floating preview" title={floating ? "Close the floating preview" : "Show the film in a small window over your other apps"} aria-pressed={floating} onClick={() => (floating ? closePreview() : void openPreview(film))}>
              <PictureInPicture2 size={17} />
            </IconButton>
          )}
          {expanded ? (
            <Button title="Back to editing  Esc" aria-keyshortcuts="F Escape" onClick={() => api.getState().setExpanded(false)}>
              <Minimize size={15} aria-hidden /> Back to editing
            </Button>
          ) : (
            <IconButton label="Expand viewer" title="Expand viewer  F" aria-keyshortcuts="F" onClick={() => api.getState().setExpanded(true)}>
              <Maximize size={16} />
            </IconButton>
          )}
        </div>
      </div>
    </>
  );
}

/** Under the control bar on Source: mark the range, read it, and add it at the timeline playhead. */
export function SourceRangeBar({ source, asset, frame, fps }: { source: SourcePreview; asset: MediaAsset; frame: Frames; fps: number }) {
  const api = useEditorApi();
  const range = sourceRange(source.markIn, source.markOut, asset.duration);
  return (
    <div className={styles.readout}>
      <Button aria-keyshortcuts="I" onClick={() => markAt(api.getState(), "in", source.frame)}>
        Mark start <kbd className={styles.kbd}>I</kbd>
      </Button>
      <Button aria-keyshortcuts="O" onClick={() => markAt(api.getState(), "out", source.frame)}>
        Mark end <kbd className={styles.kbd}>O</kbd>
      </Button>
      <span className={styles.rangeText} aria-live="polite">
        Start {formatCompact(range.start, fps)} · End {formatCompact(range.end, fps)} ·{" "}
        <span className={styles.strong}>
          {formatSeconds(range.end - range.start, fps)} selected{source.markIn === null && source.markOut === null ? " (whole file)" : ""}
        </span>
      </span>
      <Button variant="primary" title="Add it at the playhead  ," onClick={() => void addFromSource(api.getState())}>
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
      data-marks={marks ? "" : undefined}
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
          {formatTimecode(hover, fps)}
          <span className={styles.total}>/ {formatTimecode(total, fps)}</span>
        </span>
      )}
    </div>
  );
}
