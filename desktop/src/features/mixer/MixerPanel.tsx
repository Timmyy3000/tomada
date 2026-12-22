import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { AlertTriangle, ArrowLeft, Headphones, PanelRightClose, Volume2, VolumeX } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { OverlayScroll } from "../../components/OverlayScroll";
import { staleSolo } from "../../domain/edits";
import type { Track } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { RoleIcon } from "../timeline/TrackMenu";
import { isAudioTrack, ROLE_LABEL } from "../timeline/trackStyle";
import { readMeters, type MeterReading } from "../viewer/mixer";
import { useMixerPanel } from "./levels";
import styles from "./MixerPanel.module.css";

/** How long the master's Peak readout holds its highest value before it follows the level down again. */
const PEAK_HOLD_MS = 1500;

/** Live meter readings while the mixer shows: one read per animation frame. */
function useMeters(): MeterReading {
  const [reading, setReading] = useState<MeterReading>({ tracks: new Map(), master: [] });
  useEffect(() => {
    let raf = 0;
    const tick = () => {
      setReading(readMeters());
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, []);
  return reading;
}

/** The highest master peak over the last PEAK_HOLD_MS. */
function useHeldPeak(master: number[]): number | null {
  const held = useRef<{ db: number; at: number } | null>(null);
  if (master.length === 0) return null;
  const now = performance.now();
  const db = Math.max(...master);
  if (!held.current || db >= held.current.db || now - held.current.at > PEAK_HOLD_MS) held.current = { db, at: now };
  return held.current.db;
}

/** The faders' range in dB. The engine takes -120..+24; the mixer offers the useful part. */
export const FADER_MIN = -60;
export const FADER_MAX = 12;
/**
 * Where `db` sits across a strip, 0..1 (19H): one −60…+12 scale for the fader's gain (dB) and the meters' level
 * (dBFS), so 0 dB and 0 dBFS share the guide at 5/6.
 */
export const scaleAt = (db: number) => Math.min(1, Math.max(0, (db - FADER_MIN) / (FADER_MAX - FADER_MIN)));
/** The scale's labels; at narrow widths the minor ones go, the geometry stays. */
const TICKS = [-60, -48, -36, -24, -12, 0, 12];
const MINOR = new Set([-48, -24]);
const tickText = (d: number) => (d > 0 ? `+${d}` : d < 0 ? `\u2212${-d}` : "0");

/** A level bar on the strip's scale: green to −12 dBFS, amber to 0, red only past 0 (overload). */
function Meter({ db, label, unavailable }: { db: number | undefined; label: string; unavailable?: boolean }) {
  const level = db === undefined || !Number.isFinite(db) ? 0 : scaleAt(db);
  if (unavailable) {
    // Scheduled preview sound comes mixed from the engine: say so, never a bar that reads silence.
    return <div className={styles.meter} role="img" aria-label={`${label}: not available while the engine mixes the preview`} title="Not available while the engine mixes the preview" data-unavailable="" />;
  }
  return (
    <div className={styles.meter} role="meter" aria-label={label} aria-valuemin={FADER_MIN} aria-valuemax={FADER_MAX} aria-valuenow={Math.round(FADER_MIN + level * (FADER_MAX - FADER_MIN))}>
      <div className={styles.meterFill} style={{ clipPath: `inset(0 ${(1 - level) * 100}% 0 0)` }} data-clipping={(db ?? -Infinity) >= 0 || undefined} />
    </div>
  );
}

const clampDb = (v: number) => Math.min(FADER_MAX, Math.max(FADER_MIN, Math.round(v * 2) / 2));
export const formatDb = (v: number) => (v > 0 ? `+${v}` : String(v === 0 ? 0 : v));
/** "-6", "+3", "-6.5 dB" → dB, or null. */
export const parseDb = (text: string): number | null => {
  const m = /^\s*([+-]?\d+(?:[.,]\d+)?)\s*(?:db)?\s*$/i.exec(text);
  return m ? Number(m[1]!.replace(",", ".")) : null;
};

/**
 * A level: its dB box (in the strip's header, given to `head`) and its strip: fader, meters, 0 guide and scale, all on
 * one mapping between the same bounds (19H). Engine 0.18 track and master levels. Dragging moves only this control; the level is
 * set, as one undoable edit, when the slider is let go (pointer or a step key) or a typed value is entered. Escape
 * and blur drop an uncommitted drag in either.
 */
const STEP_KEYS = new Set(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"]);
function Level({ label, db, onCommit, head, meters }: { label: string; db: number; onCommit: (db: number) => void; head: (box: ReactNode) => ReactNode; meters: ReactNode }) {
  const [draft, setDraft] = useState<number | null>(null);
  const [text, setText] = useState<string | null>(null);
  const shown = draft ?? db;
  const commit = (v: number | null) => {
    setDraft(null);
    if (v === null) return;
    const next = clampDb(v);
    if (next !== db) onCommit(next);
  };
  const box = (
    <label className={styles.db}>
      <input
        className={styles.dbInput}
        inputMode="decimal"
        aria-label={`${label} in dB`}
        value={text ?? formatDb(shown)}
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
      <span>dB</span>
    </label>
  );
  return (
    <>
      {head(box)}
      <div className={styles.strip} style={{ "--at": scaleAt(shown) } as CSSProperties}>
        <input
          className={styles.slider}
          type="range"
          min={FADER_MIN}
          max={FADER_MAX}
          step={0.5}
          value={shown}
          aria-label={label}
          aria-valuetext={`${formatDb(shown)} dB`}
          onChange={(e) => setDraft(Number(e.currentTarget.value))}
          onPointerUp={() => commit(draft)}
          onKeyDown={(e) => {
            if (e.key !== "Escape" || draft === null) return;
            e.stopPropagation();
            setDraft(null);
          }}
          onKeyUp={(e) => STEP_KEYS.has(e.key) && commit(draft)}
          onBlur={() => setDraft(null)}
        />
        <div className={styles.meters}>{meters}</div>
        <span className={styles.zero} aria-hidden />
        <div className={styles.scale} aria-hidden>
          {TICKS.map((d) => (
            <span key={d} style={{ left: `${scaleAt(d) * 100}%` }} data-minor={MINOR.has(d) || undefined} data-zero={d === 0 || undefined}>
              {tickText(d)}
            </span>
          ))}
        </div>
      </div>
    </>
  );
}

/** Audio mixer (group 19): takes over the right column. Mute is saved and is in the export; solo is for listening only. */
export function MixerPanel({ onCollapse }: { onCollapse: () => void }) {
  useLayoutEffect(() => {
    useMixerPanel.setState({ shown: true });
    return () => useMixerPanel.setState({ shown: false });
  }, []);
  const api = useEditorApi();
  const project = useEditor((s) => s.project);
  const { tracks: trackPeaks, master, tracksUnavailable } = useMeters();
  const peak = useHeldPeak(master);
  if (!project) return null;
  const tracks = project.sequence.tracks.filter(isAudioTrack);
  const twice = (t: Track) => tracks.filter((x) => x.role === t.role).length > 1;
  const name = (t: Track) => (twice(t) ? `${ROLE_LABEL[t.role]} ${t.ref}` : ROLE_LABEL[t.role]);
  const toggle = (t: Track, key: "muted" | "soloed") => {
    // A stale stored solo (see Track.storedSolo): a click clears it in the engine.
    const stale = key === "soloed" && staleSolo(t);
    const on = stale ? false : !t[key];
    const [done, doing] = stale
      ? ["Cleared the stored solo on", "Clear the stored solo on"]
      : key === "muted" ? (on ? ["Muted", "Mute"] : ["Unmuted", "Unmute"]) : on ? ["Soloed", "Solo"] : ["Stopped soloing", "Stop soloing"];
    void api.getState().edit({ type: "track", trackId: t.id, patch: { [key]: on } }, `${done} ${t.ref}`, `${doing} ${t.ref}`);
  };
  const clipping = peak !== null && peak >= 0;
  const masterDb = project.sequence.masterGainDb ?? 0;
  const setLevel = (t: Track, db: number) =>
    void api.getState().edit({ type: "track", trackId: t.id, patch: { gainDb: db } }, `${name(t)} level ${formatDb(db)} dB`, `Set ${name(t)} level`);
  const levelled = tracks.filter((t) => (t.gainDb ?? 0) !== 0);
  const resetLevels = () =>
    void api.getState().edit(
      {
        type: "batch",
        ops: [...levelled.map((t) => ({ type: "track" as const, trackId: t.id, patch: { gainDb: 0 } })), ...(masterDb !== 0 ? [{ type: "master" as const, gainDb: 0 }] : [])],
      },
      "Levels reset",
      "Reset levels",
    );

  return (
    <section className={styles.mixer} aria-label="Audio mixer">
      <header className={styles.header}>
        <IconButton label="Back to panels" onClick={() => api.getState().setMixerOpen(false)}>
          <ArrowLeft size={16} />
        </IconButton>
        <h2 className={styles.title}>Audio mixer</h2>
        <IconButton label="Collapse right panel" onClick={onCollapse}>
          <PanelRightClose size={16} />
        </IconButton>
      </header>
      <OverlayScroll className={styles.body} wrapperClassName={styles.bodyWrap}>
        <div className={styles.section}>
          <div className={styles.sectionHead}>
            <h3 className={styles.sectionTitle}>Tracks</h3>
            <Button variant="quiet" compact disabled={levelled.length === 0 && masterDb === 0} onClick={resetLevels} title="Set every track and the master back to 0 dB">
              Reset levels
            </Button>
          </div>
          {tracks.length === 0 && <p className={styles.note}>No sound tracks yet.</p>}
          {tracks.map((t) => (
            <div key={t.id} className={styles.track} data-track={t.id}>
              <Level
                label={`${name(t)} level`}
                db={t.gainDb ?? 0}
                onCommit={(db) => setLevel(t, db)}
                meters={<Meter db={trackPeaks.get(t.id)} label={`${name(t)} meter`} unavailable={!!tracksUnavailable} />}
                head={(box) => (
                  <div className={styles.trackHead}>
                    <span className={styles.trackName}>
                      <RoleIcon role={t.role} />
                      {name(t)}
                    </span>
                    {box}
                    <IconButton label={`Mute ${name(t)}`} title={t.muted ? `Unmute ${name(t)}` : `Mute ${name(t)} (also in the export)`} aria-pressed={t.muted} className={styles.toggle} onClick={() => toggle(t, "muted")}>
                      {t.muted ? <VolumeX size={16} /> : <Volume2 size={16} />}
                    </IconButton>
                    <IconButton label={`Solo ${name(t)}`} title={staleSolo(t) ? "Stored solo, not applied" : t.soloed ? `Stop soloing ${name(t)}` : `Solo ${name(t)} (listening only, not in the export)`} aria-pressed={t.soloed} data-stale={staleSolo(t) ? "" : undefined} className={styles.toggle} onClick={() => toggle(t, "soloed")}>
                      <Headphones size={16} />
                    </IconButton>
                  </div>
                )}
              />
            </div>
          ))}
        </div>
        <div className={styles.section + " " + styles.master}>
          <Level
            label="Master level"
            db={masterDb}
            onCommit={(db) => void api.getState().edit({ type: "master", gainDb: db }, `Master level ${formatDb(db)} dB`, "Set master level")}
            head={(box) => (
              <div className={styles.masterHead}>
                <h3 className={styles.sectionTitle}>Master</h3>
                {box}
              </div>
            )}
            meters={
              <>
                <Meter db={master[0]} label="Master meter, left" />
                <Meter db={master[1]} label="Master meter, right" />
              </>
            }
          />
          <p className={styles.peak}>
            <span className={styles.peakLabel}>Peak</span>
            <span className={styles.peakValue} data-clipping={clipping || undefined}>
              {peak === null || !Number.isFinite(peak) ? "–" : `${peak > 0 ? "+" : ""}${peak.toFixed(1).replace("-", "\u2212")} dBFS`}
            </span>
            {clipping && (
              <span className={styles.clipping} role="status">
                <AlertTriangle size={14} aria-hidden /> Clipping
              </span>
            )}
          </p>
        </div>
      </OverlayScroll>
    </section>
  );
}
