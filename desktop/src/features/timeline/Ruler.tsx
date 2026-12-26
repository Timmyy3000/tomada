import { useCallback, useMemo, useSyncExternalStore, type CSSProperties, type HTMLAttributes, type PointerEvent as ReactPointerEvent, type ReactNode, type RefObject } from "react";
import { beginItemDrag } from "../../app/dnd/itemDrag";
import { formatCompact, formatRuler } from "../../domain/time";
import { useEditor, useEditorApi } from "../../state/store";
import { RULER_HEIGHT, rulerSteps, tickLabelLeft, timeToX } from "./timelineMath";
import type { Moment } from "../../domain/moments";
import { covered, MomentList, MomentMarks, momentPlaces } from "./Moments";
import { clock } from "./names";
import styles from "./Timeline.module.css";
import type { Viewport } from "./viewport";
import type { Span } from "./useRulerDrag";

/** Top of the playhead shaft in the ruler band; its cap sits 6 px below. */
const PLAYHEAD_TOP = 4;

/*
 * The playhead moves every frame while playing. Only what shows it reads the frame (the playhead, the timecode, the
 * ruler labels beside it); the rest of the timeline, every clip and waveform, doesn't render on a tick.
 */
export function Playhead({
  heads,
  ppf,
  scroller,
  style,
  children,
  ...rest
}: { heads: number; ppf: number; scroller: RefObject<HTMLElement | null>; style: CSSProperties; children?: ReactNode } & HTMLAttributes<HTMLDivElement>) {
  const x = useEditor((s) => heads + timeToX(s.frame, ppf));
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
  // On whole pixels: between two its line looks soft.
  const view = scroller.current?.clientWidth;
  const outside = x < left + heads || (view !== undefined && view > 0 && x > left + view);
  return (
    <div className={styles.playhead} style={{ ...style, left: 0, transform: `translateX(${Math.round(x)}px)`, ...(outside ? { visibility: "hidden" } : {}) }} data-outside={outside || undefined} {...rest}>
      {children}
    </div>
  );
}

/** A ruler label, moved aside when the playhead is on it: it renders only when its own place changes. */
function TickLabel({ x, ppf, end, alone, children }: { x: number; ppf: number; end: number; /** No playhead is shown. */ alone: boolean; children: ReactNode }) {
  const left = useEditor((s) => tickLabelLeft(x, alone ? -Infinity : timeToX(s.frame, ppf), end));
  return (
    <span className={styles.tickLabel} style={{ left }}>
      {children}
    </span>
  );
}

/** The band over the tracks: the ruler with its marked range, and the playhead's head. `children` are the readouts that ride with it. */
export function RulerBand({
  heads,
  fps,
  ppf,
  width,
  view,
  scroller,
  empty,
  liveRange,
  marking,
  moments,
  onRulerPointerDown,
  onPlayheadPointerDown,
  children,
}: {
  /** The track heads' width: the lanes begin after them. */
  heads: number;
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
  moments: readonly Moment[] | undefined;
  onRulerPointerDown: (e: ReactPointerEvent<HTMLDivElement>) => void;
  onPlayheadPointerDown: (e: ReactPointerEvent<HTMLElement>) => void;
  children: ReactNode;
}) {
  const api = useEditorApi();
  const steps = rulerSteps(ppf * fps, fps);
  const majorTicks: number[] = [];
  // One path for all the small marks: a view can have hundreds, and each on a whole pixel, as the browser puts a box.
  let marks = "";
  const endSec = width / (ppf * fps);
  const perSec = ppf * fps;
  const firstTick = Math.max(0, Math.floor(view.x0 / perSec / steps.minor));
  const lastSec = Math.min(endSec + 1e-6, view.x1 / perSec);
  for (let n = firstTick; n * steps.minor <= lastSec; n++) {
    const sec = n * steps.minor;
    const isMajor = Math.abs(sec / steps.major - Math.round(sec / steps.major)) < 1e-6;
    if (isMajor) majorTicks.push(sec);
    else if (!empty) marks += `M${Math.round(timeToX(sec * fps, ppf)) + 0.5} 20V24`;
  }
  const says = (sec: number) => (steps.major < 1 ? clock(Math.round(sec * fps), fps) : formatRuler(Math.round(sec * fps), fps));
  const labelWidth = Math.ceil(says(endSec).length * 6.4);
  const named = useMemo(() => (empty ? [] : momentPlaces(moments ?? [], ppf, steps.major * perSec, labelWidth)), [empty, moments, ppf, steps.major, perSec, labelWidth]);
  /** On a name it goes to that time exactly; the drag goes on from there. */
  const press = (e: ReactPointerEvent<HTMLDivElement>) => {
    onRulerPointerDown(e);
    const id = (e.target as Element).closest<HTMLElement>("[data-moment]")?.dataset.moment;
    const at = moments?.find((m) => m.id === id)?.at;
    if (at !== undefined && e.button === 0 && !e.shiftKey && !api.getState().picking) api.getState().seek(at);
  };
  return (
    <div className={styles.rulerBand} data-ruler-band data-empty={empty || undefined}>
      <div className={styles.rulerCover} style={{ width: heads }} aria-hidden />
      <div
        className={styles.ruler}
        data-time-area
        style={{ left: heads, width }}
        onPointerDown={press}
        aria-hidden
      >
        <svg className={styles.minor} width={width} height={24}>
          <path d={marks} />
        </svg>
        {majorTicks.map((sec) => {
          const x = timeToX(sec * fps, ppf);
          // Half a label beside a name reads as part of it.
          const under = covered(named, x, labelWidth);
          return (
            <span key={`M${sec}`} className={styles.major} style={{ left: x }}>
              {!under && (
                <TickLabel x={x} ppf={ppf} end={width} alone={empty}>
                  {says(sec)}
                </TickLabel>
              )}
            </span>
          );
        })}
        <MomentMarks places={named} fps={fps} x0={view.x0} x1={view.x1} />
        {liveRange && (
          <span
            className={styles.range}
            style={{ left: timeToX(liveRange.start, ppf), width: Math.max(2, timeToX(liveRange.end - liveRange.start, ppf)) }}
            title="Drag to the chat to reference this range"
            onPointerDown={(e) => {
              e.stopPropagation();
              if (e.button !== 0 || marking) return;
              const label = `${formatCompact(liveRange.start, fps)}–${formatCompact(liveRange.end, fps)}`;
              beginItemDrag({ kind: "reference", target: { kind: "range", start: liveRange.start, end: liveRange.end, label } }, e);
            }}
          />
        )}
      </div>
      {!empty && moments && <MomentList moments={moments} fps={fps} />}
      {/* The playhead's head and the live readouts ride with the ruler. */}
      {!empty && (
        <Playhead heads={heads} ppf={ppf} scroller={scroller} style={{ top: PLAYHEAD_TOP, height: RULER_HEIGHT - PLAYHEAD_TOP }} data-playhead-head>
          <span className={styles.cap} onPointerDown={onPlayheadPointerDown} aria-hidden />
        </Playhead>
      )}
      {children}
    </div>
  );
}
