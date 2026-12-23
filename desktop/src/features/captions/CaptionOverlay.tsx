import { useLayoutEffect, useRef, type CSSProperties } from "react";
import { cueAt, styleOf } from "../../domain/captions";
import type { Frames, Sequence } from "../../domain/types";
import styles from "./CaptionOverlay.module.css";

/**
 * The width of each line, from its text's client rects. A line is several rects when it mixes directions (a Hebrew
 * word in a Latin cue) or fonts, and those can differ in top and height, so rects belong together when their middles
 * are within half a rect of each other. Tops alone would split a line, and overlap would join tight ones.
 */
export function lineWidths(rects: Pick<DOMRect, "left" | "right" | "top" | "bottom">[]): number[] {
  const lines: { mid: number; height: number; left: number; right: number }[] = [];
  for (const r of rects) {
    const [mid, height] = [(r.top + r.bottom) / 2, r.bottom - r.top];
    const line = lines.find((l) => Math.abs(l.mid - mid) < Math.min(l.height, height) / 2);
    if (line) {
      line.left = Math.min(line.left, r.left);
      line.right = Math.max(line.right, r.right);
    } else if (height > 0) lines.push({ mid, height, left: r.left, right: r.right });
  }
  return lines.map((l) => l.right - l.left);
}

/**
 * Narrow a wrapped caption to its widest line, as the engine sizes its box (src/captions.rs: the widest line, and
 * the padding around it, which the CSS draws outside this width). A shrink-to-fit block that wraps takes the whole
 * wrap width; the lines' own rects don't. Narrowing to the widest line never changes the wrap: every line still
 * fits, and no word that didn't fit before does now.
 */
function fitToWidestLine(el: HTMLElement) {
  el.style.width = "";
  const range = document.createRange?.();
  if (!range?.getClientRects) return;
  range.selectNodeContents(el);
  const widths = lineWidths(Array.from(range.getClientRects()));
  if (widths.length < 2) return;
  const widest = Math.max(...widths);
  // A hair over, so rounding to layout units never makes the widest line wrap.
  el.style.width = `${widest + 0.05}px`;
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
    // A face loads when it is first used (Bold, or another alphabet's file), after this measured its stand-in: fit
    // again once the faces this text needs are in.
    let live = true;
    void document.fonts
      ?.load(`${s?.weight} 72px "${s?.font}", "DM Sans"`, el.textContent ?? "")
      .then(() => live && fitToWidestLine(el), () => {});
    return () => {
      live = false;
      ro?.disconnect();
    };
  }, [cue?.text, s?.font, s?.weight, s?.size, s?.background, seq.frame.width]);

  if (!track || !cue || !s) return null;
  const px = (n: number) => `calc(${n / seq.frame.width} * 100cqw)`;
  return (
    <div className={styles.place} data-position={s.position} style={{ "--cap-pad": px(seq.frame.height * 0.08) } as CSSProperties} data-testid="viewer-caption">
      <span
        ref={ref}
        className={styles.text}
        data-background={s.background}
        data-outlined={s.outline > 0 || undefined}
        style={{ fontFamily: `"${s.font}", var(--font-sans)`, fontWeight: s.weight, fontSize: px(s.size), color: s.color, ...(s.outline ? { WebkitTextStroke: `${px(2 * s.outline)} ${s.outlineColor}`, "--cap-outline": px(s.outline) } : {}) } as CSSProperties}
      >
        {cue.text}
      </span>
    </div>
  );
}
