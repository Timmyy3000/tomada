import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { PointerReadout } from "./PointerReadout";
import styles from "./Splitter.module.css";

export const SPLITTER_STEP = 16;
export const SPLITTER_BIG_STEP = 64;

export interface SplitterProps {
  /** "vertical" divides columns (drag left/right); "horizontal" divides rows (drag up/down). */
  orientation: "vertical" | "horizontal";
  label: string;
  /** Rendered size of the panel this divider sizes, in CSS px. */
  value: number;
  min: number;
  max: number;
  /**
   * +1 when moving right/down grows the panel (a panel left of or above the divider),
   * -1 when it shrinks it (the right dock, the timeline below the viewer).
   */
  direction: 1 | -1;
  /** Live size during a drag. `null` ends the preview (commit or cancel). */
  onPreview(px: number | null): void;
  /** Store a new preferred size. */
  onCommit(px: number): void;
  /** Enter or double-click: collapse a side panel, or return the timeline to auto height. */
  onToggle?(): void;
  className?: string | undefined;
}

const clamp = (v: number, min: number, max: number) => Math.round(Math.min(max, Math.max(min, v)));

/**
 * A focusable divider in the 8 px gutter between two panels (WAI-ARIA window splitter).
 * Drag with pointer capture, arrows step 16 px (Shift 64), Home/End jump to the limits,
 * Escape during a drag restores the size from before it.
 */
export function Splitter({ orientation, label, value, min, max, direction, onPreview, onCommit, onToggle, className }: SplitterProps) {
  const [dragging, setDragging] = useState(false);
  /** Where the pointer is and the size it gives, once it has moved. */
  const [at, setAt] = useState<{ x: number; y: number; px: number } | null>(null);
  const drag = useRef<{ id: number; start: number; from: number; px: number; moved: boolean } | null>(null);
  const vertical = orientation === "vertical";
  const props = useRef({ onPreview, onCommit });
  props.current = { onPreview, onCommit };

  const end = (commit: boolean) => {
    const d = drag.current;
    if (!d) return;
    drag.current = null;
    setDragging(false);
    setAt(null);
    props.current.onPreview(null);
    if (commit && d.moved) props.current.onCommit(d.px);
  };

  // Escape cancels from anywhere while dragging, before the shell's own Escape handling sees it.
  useEffect(() => {
    if (!dragging) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      end(false);
    };
    window.addEventListener("keydown", onKey, true);
    // Keep the resize cursor and stop text selection while the pointer is outside the divider.
    const body = document.body.style;
    const prev = { cursor: body.cursor, userSelect: body.userSelect };
    body.cursor = vertical ? "col-resize" : "row-resize";
    body.userSelect = "none";
    return () => {
      window.removeEventListener("keydown", onKey, true);
      body.cursor = prev.cursor;
      body.userSelect = prev.userSelect;
    };
  }, [dragging, vertical]);

  const onPointerDown = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    drag.current = { id: e.pointerId, start: vertical ? e.clientX : e.clientY, from: value, px: value, moved: false };
    setDragging(true);
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    const delta = (vertical ? e.clientX : e.clientY) - d.start;
    const px = clamp(d.from + direction * delta, min, max);
    d.moved = d.moved || delta !== 0;
    if (d.moved) setAt({ x: e.clientX, y: e.clientY, px });
    if (px === d.px) return;
    d.px = px;
    props.current.onPreview(px);
  };
  const onPointerUp = (e: PointerEvent<HTMLDivElement>) => {
    if (drag.current?.id !== e.pointerId) return;
    e.currentTarget.releasePointerCapture?.(e.pointerId);
    end(true);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (drag.current) return;
    const step = e.shiftKey ? SPLITTER_BIG_STEP : SPLITTER_STEP;
    const [less, more] = vertical ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
    let next: number | undefined;
    if (e.key === less) next = value - direction * step;
    else if (e.key === more) next = value + direction * step;
    else if (e.key === "Home") next = min;
    else if (e.key === "End") next = max;
    else if (e.key === "Enter" && onToggle) {
      e.preventDefault();
      onToggle();
      return;
    }
    if (next === undefined) return;
    e.preventDefault();
    const px = clamp(next, min, max);
    if (px !== value) onCommit(px);
  };

  return (
    <div
      role="separator"
      aria-orientation={orientation}
      aria-label={label}
      aria-valuenow={Math.round(value)}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      className={[styles.splitter, vertical ? styles.vertical : styles.horizontal, className].filter(Boolean).join(" ")}
      data-dragging={dragging || undefined}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={() => end(false)}
      onLostPointerCapture={() => end(true)}
      onKeyDown={onKeyDown}
      onDoubleClick={onToggle}
    >
      <span className={styles.grip} aria-hidden />
      {at && (
        <PointerReadout x={at.x} y={at.y}>
          {at.px}
        </PointerReadout>
      )}
    </div>
  );
}
