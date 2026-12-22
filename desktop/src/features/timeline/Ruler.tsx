import { useCallback, useState, useSyncExternalStore, type CSSProperties, type HTMLAttributes, type PointerEvent as ReactPointerEvent, type ReactNode, type RefObject } from "react";
import { Plus, Film, AudioLines } from "lucide-react";
import { IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { beginItemDrag } from "../../app/dnd/itemDrag";
import { formatCompact, formatRuler } from "../../domain/time";
import { useEditor, useEditorApi } from "../../state/store";
import { MAX_ROWS_PER_KIND, nextRow, rowKind, type RowKind } from "./editMath";
import { RULER_HEIGHT, rulerSteps, tickLabelLeft, timeToX, TRACK_AREA_LEFT } from "./timelineMath";
import styles from "./Timeline.module.css";
import type { Viewport } from "./viewport";
import type { Span } from "./useRulerDrag";

/** Top of the playhead shaft in the ruler band; its 10 px cap sits 8 px above, at y 2. */
const PLAYHEAD_TOP = 10;

/*
 * The playhead moves every frame while playing. Only what shows it reads the frame (the playhead, the timecode, the
 * ruler labels beside it); the rest of the timeline, every clip and waveform, doesn't render on a tick.
 */
export function Playhead({
  ppf,
  scroller,
  style,
  children,
  ...rest
}: { ppf: number; scroller: RefObject<HTMLElement | null>; style: CSSProperties; children?: ReactNode } & HTMLAttributes<HTMLDivElement>) {
  const x = useEditor((s) => TRACK_AREA_LEFT + timeToX(s.frame, ppf));
  // Scrolled past, the playhead sat under the sticky track headers and its cap showed as a red sliver at their edge:
  // it shows only over the lanes in view. Reads the scroll itself, so scrolling renders the playhead, not the timeline.
  const left = useSyncExternalStore(
    useCallback(
      (change: () => void) => {
        const el = scroller.current;
        el?.addEventListener("scroll", change, { passive: true });
        return () => el?.removeEventListener("scroll", change);
      },
      [scroller],
    ),
    () => scroller.current?.scrollLeft ?? 0,
  );
  const view = scroller.current?.clientWidth;
  const outside = x < left + TRACK_AREA_LEFT || (view !== undefined && view > 0 && x > left + view);
  return (
    <div className={styles.playhead} style={{ ...style, left: 0, transform: `translateX(${x - 1}px)`, ...(outside ? { visibility: "hidden" } : {}) }} data-outside={outside || undefined} {...rest}>
      {children}
    </div>
  );
}

/** A ruler label, moved aside when the playhead is on it: it renders only when its own place changes. */
function TickLabel({ x, ppf, end, children }: { x: number; ppf: number; end: number; children: ReactNode }) {
  const left = useEditor((s) => tickLabelLeft(x, timeToX(s.frame, ppf), end));
  return (
    <span className={styles.tickLabel} style={{ left }}>
      {children}
    </span>
  );
}

/** The band over the tracks: Add track, the ruler with its marked range, and the playhead's head. `children` are the readouts that ride with it. */
export function RulerBand({
  fps,
  ppf,
  width,
  view,
  scroller,
  empty,
  liveRange,
  marking,
  onRulerPointerDown,
  onPlayheadPointerDown,
  children,
}: {
  fps: number;
  ppf: number;
  /** Of the lanes, in px. */
  width: number;
  /** Only its ticks are drawn. */
  view: Viewport;
  scroller: RefObject<HTMLElement | null>;
  empty: boolean;
  /** The marked range, or the one being marked (`marking`). */
  liveRange: Span | null;
  marking: boolean;
  onRulerPointerDown: (e: ReactPointerEvent<HTMLDivElement>) => void;
  onPlayheadPointerDown: (e: ReactPointerEvent<HTMLElement>) => void;
  children: ReactNode;
}) {
  const steps = rulerSteps(ppf * fps);
  const majorTicks: number[] = [];
  const minorTicks: number[] = [];
  const endSec = width / (ppf * fps);
  const perSec = ppf * fps;
  const firstTick = Math.max(0, Math.floor(view.x0 / perSec / steps.minor));
  const lastSec = Math.min(endSec + 1e-6, view.x1 / perSec);
  for (let n = firstTick; n * steps.minor <= lastSec; n++) {
    const sec = n * steps.minor;
    const isMajor = Math.abs(sec / steps.major - Math.round(sec / steps.major)) < 1e-6;
    (isMajor ? majorTicks : minorTicks).push(sec);
  }
  return (
    <div className={styles.rulerBand} data-ruler-band>
      <div className={styles.rulerCover} style={{ width: TRACK_AREA_LEFT }}>
        <span className={styles.tracksLabel} aria-hidden>
          Tracks
        </span>
        {/* Empty: Import media and dropping are the only actions (founder decision); no tracks to add into. */}
        {!empty && <AddTrack />}
      </div>
      <div
        className={styles.ruler}
        data-time-area
        style={{ left: TRACK_AREA_LEFT, width }}
        onPointerDown={onRulerPointerDown}
        aria-hidden
      >
        {minorTicks.map((sec) => (
          <span key={`m${sec}`} className={styles.minor} style={{ left: timeToX(sec * fps, ppf) }} />
        ))}
        {majorTicks.map((sec) => {
          const x = timeToX(sec * fps, ppf);
          return (
            <span key={`M${sec}`} className={styles.major} style={{ left: x }}>
              <TickLabel x={x} ppf={ppf} end={width}>
                {formatRuler(Math.round(sec * fps), fps)}
              </TickLabel>
            </span>
          );
        })}
        {liveRange && (
          <span
            className={styles.range}
            style={{ left: timeToX(liveRange.start, ppf), width: Math.max(2, timeToX(liveRange.end - liveRange.start, ppf)) }}
            title="Drag to the Agent to reference this range"
            onPointerDown={(e) => {
              e.stopPropagation();
              if (e.button !== 0 || marking) return;
              const label = `${formatCompact(liveRange.start, fps)}–${formatCompact(liveRange.end, fps)}`;
              beginItemDrag({ kind: "reference", target: { kind: "range", start: liveRange.start, end: liveRange.end, label } }, e);
            }}
          />
        )}
      </div>
      {/* The playhead's head and the live readouts ride with the ruler. */}
      {!empty && (
        <Playhead ppf={ppf} scroller={scroller} style={{ top: PLAYHEAD_TOP, height: RULER_HEIGHT - PLAYHEAD_TOP }} data-playhead-head>
          <span className={styles.cap} onPointerDown={onPlayheadPointerDown} aria-hidden />
        </Playhead>
      )}
      {children}
    </div>
  );
}

/* Add track (the "Tracks +" corner): an empty row, one edit, one undo. */
function AddTrack() {
  const api = useEditorApi();
  const [addOpen, setAddOpen] = useState(false);
  const addTrack = (kind: RowKind) => {
    setAddOpen(false);
    const s = api.getState();
    if (!s.project) return;
    const noun = kind === "picture" ? "video" : "audio";
    if (s.project.sequence.tracks.filter((t) => rowKind(t) === kind).length >= MAX_ROWS_PER_KIND) {
      return s.notify(`${MAX_ROWS_PER_KIND} ${noun} tracks is the limit.`);
    }
    const row = nextRow(s.project.sequence.tracks, kind);
    void s.edit({ type: "addTrack", track: row.track, index: row.index }, `Added ${noun} track ${row.track.ref}`, `Add ${row.track.ref}`);
  };
  return (
    <Popover
      open={addOpen}
      onClose={() => setAddOpen(false)}
      label="Add track"
      placement="below"
      trigger={
        <IconButton label="Add track" muted className={styles.addTrack} data-popover-trigger aria-expanded={addOpen} onClick={() => setAddOpen((o) => !o)}>
          <Plus size={16} />
        </IconButton>
      }
    >
      <div className={styles.menu}>
        {/* dark-headers.png: the kind's icon before each row. */}
        <button type="button" className={`${styles.menuRow} ${styles.menuRowIcon}`} onClick={() => addTrack("picture")}>
          <Film size={16} aria-hidden />
          Add video track
        </button>
        <button type="button" className={`${styles.menuRow} ${styles.menuRowIcon}`} onClick={() => addTrack("sound")}>
          <AudioLines size={16} aria-hidden />
          Add audio track
        </button>
      </div>
    </Popover>
  );
}
