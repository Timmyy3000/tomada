import { useLayoutEffect, useRef, useState, type CSSProperties } from "react";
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
  const range = el.ownerDocument.createRange?.();
  if (!range?.getClientRects) return;
  range.selectNodeContents(el.firstChild ?? el);
  const widths = lineWidths(Array.from(range.getClientRects()));
  if (widths.length < 2) return;
  const widest = Math.max(...widths);
  // A hair over, so rounding to layout units never makes the widest line wrap.
  el.style.width = `${widest + 0.05}px`;
}

/** A line of an outlined caption: its words, and where they begin, px from the caption's left and top. */
export interface DrawnLine {
  text: string;
  x: number;
  /** Its baseline. */
  y: number;
}

/**
 * The lines the browser broke the caption into. An outline is drawn of all of them before the letters of any: a stroke of
 * the text itself goes line by line, over the letters of the line above, and with spikes where the engine's is round.
 */
function linesOf(el: HTMLElement): DrawnLine[] {
  // Of the page it is drawn in, which can be the floating preview's: a text there is none of this page's Text.
  const words = el.firstChild as Text | null;
  const range = el.ownerDocument.createRange?.();
  if (words?.nodeType !== 3 || !range?.getClientRects) return [];
  const box = el.getBoundingClientRect();
  const css = getComputedStyle(el);
  const tall = parseFloat(css.lineHeight);
  const pen = document.createElement("canvas").getContext("2d");
  if (pen) pen.font = css.font;
  const m = pen?.measureText("x");
  const down = tall / 2 + (m ? (m.fontBoundingBoxAscent - m.fontBoundingBoxDescent) / 2 : 0);
  const lines: (DrawnLine & { row: number })[] = [];
  for (let i = 0; i < words.length; i++) {
    range.setStart(words, i);
    range.setEnd(words, i + 1);
    const r = range.getClientRects()[0];
    const char = words.data[i]!;
    let line = lines.at(-1);
    if (r && /\S/.test(char)) {
      const row = Math.round(((r.top + r.bottom) / 2 - box.top) / tall - 0.5);
      if (line?.row !== row) lines.push((line = { row, text: "", x: Infinity, y: row * tall + down }));
      line.x = Math.min(line.x, r.left - box.left);
    }
    if (line) line.text += char;
  }
  return lines.map(({ text, x, y }) => ({ text: text.trimEnd(), x, y }));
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
  const outlined = !!s?.outline;
  const [lines, setLines] = useState<DrawnLine[]>([]);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      fitToWidestLine(el);
      setLines((was) => (outlined ? linesOf(el) : was.length ? [] : was));
    };
    measure();
    // The frame box scales with the viewer, and the text with it: fit again when it does.
    const page = el.ownerDocument;
    const Observer = (page.defaultView as typeof globalThis | null)?.ResizeObserver;
    const ro = Observer ? new Observer(measure) : null;
    if (el.parentElement) ro?.observe(el.parentElement);
    // A face loads when it is first used (Bold, or another alphabet's file), after this measured its stand-in: fit
    // again once the faces this text needs are in.
    let live = true;
    void page.fonts
      ?.load(`${s?.weight} 72px "${s?.font}", "DM Sans"`, el.textContent ?? "")
      .then(() => live && measure(), () => {});
    return () => {
      live = false;
      ro?.disconnect();
    };
  }, [cue?.text, s?.font, s?.weight, s?.size, s?.background, outlined, seq.frame.width]);

  if (!track || !cue || !s) return null;
  const letters = lines.map((l, i) => (
    <text key={i} x={l.x} y={l.y}>
      {l.text}
    </text>
  ));
  const px = (n: number) => `calc(${n / seq.frame.width} * 100cqw)`;
  return (
    <div className={styles.place} data-position={s.position} style={{ "--cap-pad": px(seq.frame.height * 0.08) } as CSSProperties} data-testid="viewer-caption">
      <span
        ref={ref}
        className={styles.text}
        data-background={s.background}
        data-outlined={(outlined && lines.length > 0) || undefined}
        style={{ fontFamily: `"${s.font}", var(--font-sans)`, fontWeight: s.weight, fontSize: px(s.size), color: s.color, ...(outlined ? { "--cap-outline": px(s.outline) } : {}) } as CSSProperties}
      >
        {cue.text}
        {outlined && lines.length > 0 && (
          <svg className={styles.drawn} aria-hidden>
            <g className={styles.outline} fill={s.outlineColor} stroke={s.outlineColor}>
              {letters}
            </g>
            <g fill={s.color}>{letters}</g>
          </svg>
        )}
      </span>
    </div>
  );
}
