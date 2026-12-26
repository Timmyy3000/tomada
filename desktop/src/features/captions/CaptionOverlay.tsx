import { useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type SVGProps } from "react";
import { cueAt, litOf, onColour, placedMiddle, spokenFrom, styleOf } from "../../domain/captions";
import type { CaptionStyle, Frames, Sequence } from "../../domain/types";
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

/** A line of a caption, or one of its words: what it says, and where it begins, px from the caption's left and top. */
export interface DrawnLine {
  text: string;
  x: number;
  /** Its baseline. */
  y: number;
  width: number;
  /** Its type size, px. */
  size: number;
  /** Which of the caption's words it is, or its first: one that is broken at a hyphen is two of these. */
  word: number;
}

/**
 * The lines the browser broke the caption into. An outline is drawn of all of them before the letters of any: a stroke of
 * the text itself goes line by line, over the letters of the line above, and with spikes where the engine's is round.
 * `apart`: each word by itself, for a look that follows the voice. The browser lays the whole of it out either way, so
 * nothing moves when the next word comes.
 */
function linesOf(el: HTMLElement, apart = false): DrawnLine[] {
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
  let between = true;
  let word = -1;
  for (let i = 0; i < words.length; i++) {
    range.setStart(words, i);
    range.setEnd(words, i + 1);
    const r = range.getClientRects()[0];
    const char = words.data[i]!;
    let line = lines.at(-1);
    const space = /\p{White_Space}/u.test(char);
    if (between && !space) word++;
    if (r && !space) {
      const row = Math.round(((r.top + r.bottom) / 2 - box.top) / tall - 0.5);
      if (line?.row !== row || (apart && between)) lines.push((line = { row, text: "", x: Infinity, y: row * tall + down, width: 0, size: parseFloat(css.fontSize) || 0, word }));
      const right = Math.max(line.width ? line.x + line.width : -Infinity, r.right - box.left);
      line.x = Math.min(line.x, r.left - box.left);
      line.width = right - line.x;
    }
    between = space;
    if (line) line.text += char;
  }
  return lines.map(({ row: _row, text, ...at }) => ({ ...at, text: text.trimEnd() }));
}

/** A word drawn by itself: one that is read to the left keeps its comma on that side, as in its line. */
const apart = (word: string) => (/[\u0590-\u08ff\ufb1d-\ufdff\ufe70-\ufefc]/.test(/\p{L}/u.exec(word)?.[0] ?? "") ? `\u200f${word}\u200f` : word);

/** Seconds a word takes to pop in, and of those the ones it fades in. */
const POP = 0.2;
const FADE = 0.08;

/** The words of a caption that follows the voice, at one frame, as src/spoken.rs draws them. */
function Spoken({ words, style: s, starts, frame, fps }: { words: DrawnLine[]; style: CaptionStyle; starts: Frames[]; frame: Frames; fps: number }) {
  const size = words[0]?.size ?? 0;
  const lit = litOf(s);
  const now = starts.findLastIndex((at) => at <= frame);
  const [outline, under, letters, over]: [ReactNode[], ReactNode[], ReactNode[], ReactNode[]] = [[], [], [], []];
  words.forEach((w, i) => {
    const spoken = w.word === now;
    const text = (
      <text key={i} x={w.x} y={w.y}>
        {apart(w.text)}
      </text>
    );
    const round = (more: SVGProps<SVGGElement> = {}) => s.outline > 0 && <g key={i} className={styles.outline} fill={s.outlineColor} stroke={s.outlineColor} {...more}>{text}</g>;
    // How long it has been there, this frame counted.
    const age = (frame - (starts[w.word] ?? 0) + 1) / fps;
    if (s.look === "pop" && age <= 0) return;
    if (s.look === "pop" && age < POP) {
      // A little too large on its way, about its own middle.
      const u = age / POP - 1;
      const [x, y] = [w.x + w.width / 2, w.y - 0.35 * size];
      const comes = { opacity: Math.min(1, age / FADE), transform: `translate(${x} ${y}) scale(${0.5 + 0.5 * (1 + 3.2 * u ** 3 + 2.2 * u ** 2)}) translate(${-x} ${-y})` };
      under.push(round(comes));
      over.push(
        <g key={i} fill={spoken ? lit : s.color} {...comes}>
          {text}
        </g>,
      );
    } else if (s.look === "box" && spoken) {
      under.push(<rect key={i} x={w.x - 0.12 * size} y={w.y - 0.86 * size} width={w.width + 0.24 * size} height={1.16 * size} rx={0.16 * size} fill={lit} />);
      over.push(
        <g key={i} fill={onColour(lit)}>
          {text}
        </g>,
      );
    } else {
      outline.push(round());
      (spoken && s.look !== "box" ? over : letters).push(
        <g key={i} fill={spoken && s.look !== "box" ? lit : s.color}>
          {text}
        </g>,
      );
    }
  });
  return (
    <>
      {outline}
      {under}
      {letters}
      {over}
    </>
  );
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
  const look = s?.look && s.look !== "none" ? s.look : null;
  const free = typeof s?.position === "object" ? s.position : null;
  const starts = useMemo(() => (look && cue ? spokenFrom(cue, seq.fps) : []), [look, cue, seq.fps]);
  const [lines, setLines] = useState<DrawnLine[]>([]);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      fitToWidestLine(el);
      el.style.translate = "";
      const frame = free && el.parentElement?.getBoundingClientRect();
      if (free && frame && frame.width > 0) {
        // Its place leaves 5% on either side, which is where lines break.
        const across = frame.width / 0.9;
        const px = across / seq.frame.width;
        const { width, height } = el.getBoundingClientRect();
        const around = Math.max(s!.outline + (s!.background === "box" ? 0.25 * s!.size : 0), look === "box" ? 0.12 * s!.size : 0);
        const at = placedMiddle(free, { width: width / px, height: height / px }, around, seq.frame);
        // From the top, in the middle across, which is where its place has it.
        el.style.translate = `${at.x * px - across / 2}px ${at.y * px - height / 2}px`;
      }
      setLines((was) => (outlined || look ? linesOf(el, !!look) : was.length ? [] : was));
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
  }, [cue?.text, s?.font, s?.weight, s?.size, s?.background, outlined, s?.outline, look, free?.x, free?.y, seq.frame.width, seq.frame.height]);

  if (!track || !cue || !s) return null;
  const letters = lines.map((l, i) => (
    <text key={i} x={l.x} y={l.y}>
      {l.text}
    </text>
  ));
  const drawn = (outlined || look) && lines.length > 0;
  const px = (n: number) => `calc(${n / seq.frame.width} * 100cqw)`;
  return (
    <div className={styles.place} data-position={free ? "free" : s.position} style={{ "--cap-pad": px(seq.frame.height * 0.08) } as CSSProperties} data-testid="viewer-caption">
      <span
        ref={ref}
        className={styles.text}
        data-background={s.background}
        data-outlined={drawn || undefined}
        style={{ fontFamily: `"${s.font}", var(--font-sans)`, fontWeight: s.weight, fontSize: px(s.size), color: s.color, ...(outlined ? { "--cap-outline": px(s.outline) } : {}) } as CSSProperties}
      >
        {cue.text}
        {drawn && (
          <svg className={styles.drawn} aria-hidden>
            {look ? (
              <Spoken words={lines} style={s} starts={starts} frame={frame} fps={seq.fps} />
            ) : (
              <>
                <g className={styles.outline} fill={s.outlineColor} stroke={s.outlineColor}>
                  {letters}
                </g>
                <g fill={s.color}>{letters}</g>
              </>
            )}
          </svg>
        )}
      </span>
    </div>
  );
}
