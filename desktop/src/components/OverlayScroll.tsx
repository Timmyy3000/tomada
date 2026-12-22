import {
  createElement,
  useCallback,
  useLayoutEffect,
  useRef,
  type HTMLAttributes,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
  type Ref,
} from "react";
import styles from "./OverlayScroll.module.css";

type Axis = "x" | "y";

/** Thumbs never get shorter than this, so they stay easy to grab. */
export const MIN_THUMB = 24;
/** How long after the last scroll event the thumb starts to fade. */
export const SCROLL_IDLE_MS = 800;
/** Gap between a thumb track and the panel's rounded corners. */
export const CORNER_INSET = 6;

export interface ThumbGeometry {
  /** False when the content fits and no thumb is drawn. */
  overflow: boolean;
  size: number;
  offset: number;
}

/** Thumb length and position along a track, from the scroller's metrics. */
export function thumbGeometry(client: number, scroll: number, position: number, track: number): ThumbGeometry {
  const range = scroll - client;
  if (range <= 0.5 || client <= 0 || track <= 0) return { overflow: false, size: 0, offset: 0 };
  const size = Math.min(track, Math.max(MIN_THUMB, (track * client) / scroll));
  const t = Math.min(1, Math.max(0, position / range));
  return { overflow: true, size, offset: (track - size) * t };
}

type Tag = "div" | "main" | "ul" | "dl" | "section";

export interface OverlayScrollProps extends HTMLAttributes<HTMLElement> {
  /** Element used for the scrolling viewport (keeps list semantics). */
  as?: Tag;
  /** Axes that can scroll and get a thumb. */
  axis?: Axis | "both";
  /** Class for the outer box: give it the flex or height rules the old scroller had. */
  wrapperClassName?: string | undefined;
  viewportRef?: Ref<HTMLElement> | undefined;
  /** Extra track insets in px, e.g. to keep the vertical thumb below a sticky ruler. */
  insets?: { top?: number; bottom?: number; left?: number; right?: number } | undefined;
  children?: ReactNode;
}

/**
 * A native scroller with its scrollbars hidden and a thin overlay thumb drawn on top.
 * Wheel, touch, keyboard and Shift+wheel stay native; the thumb only mirrors and drives
 * scrollTop/scrollLeft. Thumbs are absolutely positioned siblings of the viewport, so
 * showing them never changes the content's width.
 */
export function OverlayScroll({ as = "div", axis = "y", wrapperClassName, viewportRef, insets, className, children, ...rest }: OverlayScrollProps) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const vpRef = useRef<HTMLElement | null>(null);
  const trackRefs = { x: useRef<HTMLDivElement>(null), y: useRef<HTMLDivElement>(null) };
  const thumbRefs = { x: useRef<HTMLDivElement>(null), y: useRef<HTMLDivElement>(null) };
  const axes: Axis[] = axis === "both" ? ["x", "y"] : [axis];
  const frame = useRef(0);
  const idle = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const setViewport = useCallback(
    (el: HTMLElement | null) => {
      vpRef.current = el;
      if (typeof viewportRef === "function") viewportRef(el);
      else if (viewportRef) (viewportRef as { current: HTMLElement | null }).current = el;
    },
    [viewportRef],
  );

  const update = useCallback(() => {
    frame.current = 0;
    const vp = vpRef.current;
    const wrap = wrapRef.current;
    if (!vp || !wrap) return;
    // All reads before any write: a read after one makes the browser lay the whole panel out again.
    const read = (["x", "y"] as const).map((a) => {
      const track = trackRefs[a].current;
      const thumb = thumbRefs[a].current;
      if (!track || !thumb) return null;
      const g =
        a === "y"
          ? thumbGeometry(vp.clientHeight, vp.scrollHeight, vp.scrollTop, track.clientHeight)
          : thumbGeometry(vp.clientWidth, vp.scrollWidth, vp.scrollLeft, track.clientWidth);
      return { a, thumb, g };
    });
    for (const r of read) {
      if (!r) continue;
      const { a, thumb, g } = r;
      const key = a === "y" ? "overflowY" : "overflowX";
      if (g.overflow !== key in wrap.dataset) {
        if (g.overflow) wrap.dataset[key] = "";
        else delete wrap.dataset[key];
      }
      if (a === "y") {
        thumb.style.height = `${g.size}px`;
        thumb.style.transform = `translateY(${g.offset}px)`;
      } else {
        thumb.style.width = `${g.size}px`;
        thumb.style.transform = `translateX(${g.offset}px)`;
      }
    }
    // trackRefs/thumbRefs are stable ref objects.
  }, []);

  const schedule = useCallback(() => {
    if (frame.current) return;
    frame.current = typeof requestAnimationFrame === "function" ? requestAnimationFrame(update) : (update(), 0);
  }, [update]);

  // Re-measure when the viewport or its content changes size, or children come and go.
  useLayoutEffect(() => {
    const vp = vpRef.current;
    if (!vp) return;
    update();
    const ro = new ResizeObserver(schedule);
    const observeAll = () => {
      ro.disconnect();
      ro.observe(vp);
      for (const child of Array.from(vp.children)) ro.observe(child);
    };
    observeAll();
    const mo = typeof MutationObserver === "function" ? new MutationObserver(() => (observeAll(), schedule())) : null;
    mo?.observe(vp, { childList: true });
    const onScroll = () => {
      const wrap = wrapRef.current;
      if (wrap && !("scrolling" in wrap.dataset)) wrap.dataset.scrolling = "";
      clearTimeout(idle.current);
      idle.current = setTimeout(() => {
        if (wrapRef.current) delete wrapRef.current.dataset.scrolling;
      }, SCROLL_IDLE_MS);
      schedule();
    };
    vp.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      ro.disconnect();
      mo?.disconnect();
      vp.removeEventListener("scroll", onScroll);
      clearTimeout(idle.current);
      if (frame.current && typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame.current);
      frame.current = 0;
    };
  }, [schedule, update]);

  const onTrackPointerDown = (a: Axis) => (e: ReactPointerEvent<HTMLDivElement>) => {
    const vp = vpRef.current;
    const track = trackRefs[a].current;
    const thumb = thumbRefs[a].current;
    if (!vp || !track || !thumb || e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const y = a === "y";
    const thumbRect = thumb.getBoundingClientRect();
    const at = y ? e.clientY : e.clientX;
    const thumbStart = y ? thumbRect.top : thumbRect.left;
    const thumbEnd = y ? thumbRect.bottom : thumbRect.right;

    if (at < thumbStart || at > thumbEnd) {
      // Paging: one viewport (less a little overlap) toward the click.
      const page = (y ? vp.clientHeight : vp.clientWidth) * 0.9;
      const delta = at < thumbStart ? -page : page;
      if (y) vp.scrollTop += delta;
      else vp.scrollLeft += delta;
      schedule();
      return;
    }

    const wrap = wrapRef.current;
    const startScroll = y ? vp.scrollTop : vp.scrollLeft;
    const range = y ? vp.scrollHeight - vp.clientHeight : vp.scrollWidth - vp.clientWidth;
    const travel = (y ? track.clientHeight : track.clientWidth) - (y ? thumbRect.height : thumbRect.width);
    const ratio = travel > 0 ? range / travel : 0;
    track.setPointerCapture?.(e.pointerId);
    if (wrap) wrap.dataset.dragging = a;
    const move = (ev: PointerEvent) => {
      const next = startScroll + ((y ? ev.clientY : ev.clientX) - at) * ratio;
      if (y) vp.scrollTop = next;
      else vp.scrollLeft = next;
      schedule();
    };
    const end = () => {
      if (wrapRef.current) delete wrapRef.current.dataset.dragging;
      track.removeEventListener("pointermove", move);
      track.removeEventListener("pointerup", end);
      track.removeEventListener("pointercancel", end);
      track.releasePointerCapture?.(e.pointerId);
    };
    track.addEventListener("pointermove", move);
    track.addEventListener("pointerup", end);
    track.addEventListener("pointercancel", end);
  };

  const both = axes.length === 2;
  const i = { top: insets?.top ?? 0, bottom: insets?.bottom ?? 0, left: insets?.left ?? 0, right: insets?.right ?? 0 };

  return (
    <div ref={wrapRef} className={[styles.wrap, wrapperClassName].filter(Boolean).join(" ")} data-overlay-scroll="" onPointerEnter={schedule}>
      {createElement(
        as,
        {
          ...rest,
          ref: setViewport,
          className: [styles.viewport, axis === "y" ? styles.lockX : axis === "x" ? styles.lockY : undefined, className].filter(Boolean).join(" "),
        },
        children,
      )}
      {axes.includes("y") && (
        <div
          ref={trackRefs.y}
          className={styles.track}
          data-axis="y"
          aria-hidden
          style={{ top: CORNER_INSET + i.top, bottom: CORNER_INSET + i.bottom + (both ? 12 : 0), right: i.right }}
          onPointerDown={onTrackPointerDown("y")}
        >
          <div ref={thumbRefs.y} className={styles.thumb} />
        </div>
      )}
      {axes.includes("x") && (
        <div
          ref={trackRefs.x}
          className={styles.track}
          data-axis="x"
          aria-hidden
          style={{ left: CORNER_INSET + i.left, right: CORNER_INSET + i.right + (both ? 12 : 0), bottom: i.bottom }}
          onPointerDown={onTrackPointerDown("x")}
        >
          <div ref={thumbRefs.x} className={styles.thumb} />
        </div>
      )}
    </div>
  );
}
