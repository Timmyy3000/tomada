import { useLayoutEffect, useRef, type CSSProperties } from "react";
import { cueAt, styleOf } from "../../domain/captions";
import type { Frames, Sequence } from "../../domain/types";
import styles from "./CaptionOverlay.module.css";

/**
 * Narrow a wrapped caption to its widest line, as the engine sizes its box (src/captions.rs: the widest line plus
 * the padding). A shrink-to-fit block that wraps takes the whole wrap width; the lines' own rects don't. Narrowing
 * to the widest line never changes the wrap: every line still fits, and no word that didn't fit before does now.
 */
function fitToWidestLine(el: HTMLElement) {
  el.style.width = "";
  const range = document.createRange?.();
  if (!range?.getClientRects) return;
  range.selectNodeContents(el);
  const rects = Array.from(range.getClientRects());
  if (new Set(rects.map((r) => Math.round(r.top))).size < 2) return;
  const widest = Math.max(...rects.map((r) => r.width));
  const css = getComputedStyle(el);
  // border-box: the width carries the padding.
  el.style.width = `${Math.ceil(widest + (parseFloat(css.paddingLeft) || 0) + (parseFloat(css.paddingRight) || 0))}px`;
}

/**
 * 18C/18F: the caption under the playhead, drawn over the picture in its style. Sizes are project pixels, so they
 * scale with the frame box (100cqw is its width) and sit where the export puts them.
 */
export function CaptionOverlay({ seq, frame }: { seq: Sequence; frame: Frames }) {
  const track = seq.captions;
  const cue = track && !track.hidden ? cueAt(seq, frame) : undefined;
  const s = track && cue ? styleOf(track, cue) : undefined;
  const ref = useRef<HTMLSpanElement>(null);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    fitToWidestLine(el);
    // The frame box scales with the viewer, and the text with it: fit again when it does.
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => fitToWidestLine(el));
    if (el.parentElement) ro?.observe(el.parentElement);
    return () => ro?.disconnect();
  }, [cue?.text, s?.font, s?.weight, s?.size, s?.background, seq.frame.width]);

  if (!track || !cue || !s) return null;
  const px = (n: number) => `calc(${n / seq.frame.width} * 100cqw)`;
  return (
    <div className={styles.place} data-position={s.position} style={{ "--cap-pad": px(seq.frame.height * 0.08) } as CSSProperties} data-testid="viewer-caption">
      <span
        ref={ref}
        className={styles.text}
        data-background={s.background}
        style={{ fontFamily: `"${s.font}", var(--font-sans)`, fontWeight: s.weight, fontSize: px(s.size) }}
      >
        {cue.text}
      </span>
    </div>
  );
}
