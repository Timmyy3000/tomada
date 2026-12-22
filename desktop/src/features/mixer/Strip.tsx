import { useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { MeterReading } from "../viewer/mixer";
import { clampDb, dbText, FADER_MAX, FADER_MIN, parseDb, scaleAt, useMeters } from "./levels";
import styles from "./Mixer.module.css";

/** A live level under its fader, on the fader's own scale; red past 0. It writes itself, on each reading. */
export function Meter({ label, of }: { label: string; of: (r: MeterReading) => number | undefined }) {
  const ref = useRef<HTMLDivElement>(null);
  useMeters((r) => {
    const el = ref.current!;
    // Scheduled preview sound comes mixed from the engine: say so, never a bar that reads silence.
    const none = !!r.tracksUnavailable && !label.startsWith("Master");
    if (none !== el.hasAttribute("data-unavailable")) {
      el.toggleAttribute("data-unavailable", none);
      el.title = none ? "Not available while the engine mixes the preview" : "";
    }
    const db = of(r);
    const level = none || db === undefined || !Number.isFinite(db) ? 0 : scaleAt(db);
    el.style.setProperty("--level", String(level));
    el.setAttribute("aria-valuenow", String(Math.round(FADER_MIN + level * (FADER_MAX - FADER_MIN))));
    el.toggleAttribute("data-clipping", (db ?? -Infinity) >= 0);
  });
  return <div ref={ref} className={styles.meter} role="meter" aria-label={label} aria-valuemin={FADER_MIN} aria-valuemax={FADER_MAX} aria-valuenow={FADER_MIN} />;
}

const STEP_KEYS = new Set(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"]);

/**
 * A level: fader, meters under it and its dB. Dragging moves only this; the level is set, as one undoable edit, when the
 * fader is let go (by the pointer or a step key) or a typed value is entered. Escape and blur drop what isn't set.
 */
export function Level({ label, db, onCommit, children }: { label: string; db: number; onCommit: (db: number) => void; children: ReactNode }) {
  const [draft, setDraft] = useState<number | null>(null);
  const [text, setText] = useState<string | null>(null);
  const shown = draft ?? db;
  const commit = (v: number | null) => {
    setDraft(null);
    if (v === null) return;
    const next = clampDb(v);
    if (next !== db) onCommit(next);
  };
  return (
    <>
      <div className={styles.fader} style={{ "--at": scaleAt(shown) } as CSSProperties}>
        <input
          className={styles.slider}
          type="range"
          min={FADER_MIN}
          max={FADER_MAX}
          step={0.5}
          value={shown}
          aria-label={label}
          aria-valuetext={`${dbText(shown)} dB`}
          title="Double-click for 0 dB"
          onChange={(e) => setDraft(Number(e.currentTarget.value))}
          onPointerUp={() => commit(draft)}
          onDoubleClick={() => commit(0)}
          onKeyDown={(e) => {
            if (e.key !== "Escape" || draft === null) return;
            e.stopPropagation();
            setDraft(null);
          }}
          onKeyUp={(e) => STEP_KEYS.has(e.key) && commit(draft)}
          onBlur={() => setDraft(null)}
        />
        <div className={styles.meters}>{children}</div>
      </div>
      <input
        className={styles.db}
        inputMode="decimal"
        aria-label={`${label} in dB`}
        value={text ?? dbText(shown)}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => setText(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            commit(text === null ? null : parseDb(text));
            setText(null);
          } else if (e.key === "Escape") {
            e.stopPropagation();
            setText(null);
          }
        }}
        onBlur={() => setText(null)}
      />
    </>
  );
}
