import { useEffect, useRef, useState } from "react";
import { AlertTriangle, ArrowLeft, Headphones, PanelRightClose, Volume2, VolumeX } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { OverlayScroll } from "../../components/OverlayScroll";
import type { Track } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { RoleIcon } from "../timeline/TrackMenu";
import { isAudioTrack, ROLE_LABEL } from "../timeline/trackStyle";
import { readMeters, type MeterReading } from "../viewer/mixer";
import styles from "./MixerPanel.module.css";

/** The meters' range: -48 dBFS at the left edge, 0 at the right. */
const FLOOR_DB = -48;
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

/** A level bar: green to -12 dBFS, amber to 0, red past it. */
function Meter({ db, label }: { db: number | undefined; label: string }) {
  const level = db === undefined || !Number.isFinite(db) ? 0 : Math.min(1, Math.max(0, (db - FLOOR_DB) / -FLOOR_DB));
  return (
    <div className={styles.meter} role="meter" aria-label={label} aria-valuemin={FLOOR_DB} aria-valuemax={0} aria-valuenow={Math.round(level * -FLOOR_DB + FLOOR_DB)}>
      <div className={styles.meterFill} style={{ clipPath: `inset(0 ${(1 - level) * 100}% 0 0)` }} data-clipping={(db ?? -Infinity) >= 0 || undefined} />
    </div>
  );
}

/**
 * A level that the engine can't store yet (track gain, master level): shown at 0 dB and disabled, so the layout
 * is the one that ships. Each clip's own volume is set in Properties.
 */
function Fader({ label }: { label: string }) {
  return (
    <div className={styles.fader}>
      <input className={styles.slider} type="range" min={-60} max={12} step={0.5} value={0} disabled aria-label={label} readOnly />
      <output className={styles.db} aria-label={`${label} value`}>
        0<span className={styles.unit}>dB</span>
      </output>
    </div>
  );
}

/** Audio mixer (group 19): takes over the right column. Mute is saved and is in the export; solo is for listening only. */
export function MixerPanel({ onCollapse }: { onCollapse: () => void }) {
  const api = useEditorApi();
  const project = useEditor((s) => s.project);
  const { tracks: trackPeaks, master } = useMeters();
  const peak = useHeldPeak(master);
  if (!project) return null;
  const tracks = project.sequence.tracks.filter(isAudioTrack);
  const twice = (t: Track) => tracks.filter((x) => x.role === t.role).length > 1;
  const name = (t: Track) => (twice(t) ? `${ROLE_LABEL[t.role]} ${t.ref}` : ROLE_LABEL[t.role]);
  const toggle = (t: Track, key: "muted" | "soloed") => {
    const on = !t[key];
    const [done, doing] = key === "muted" ? (on ? ["Muted", "Mute"] : ["Unmuted", "Unmute"]) : on ? ["Soloed", "Solo"] : ["Stopped soloing", "Stop soloing"];
    void api.getState().edit({ type: "track", trackId: t.id, patch: { [key]: on } }, `${done} ${t.ref}`, `${doing} ${t.ref}`);
  };
  const clipping = peak !== null && peak >= 0;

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
            <Button variant="quiet" compact disabled title="Track levels come with the next engine update">
              Reset levels
            </Button>
          </div>
          <p className={styles.note}>Track and master levels come with the next engine update. Set a clip's volume in Properties.</p>
          {tracks.length === 0 && <p className={styles.note}>No sound tracks yet.</p>}
          {tracks.map((t) => (
            <div key={t.id} className={styles.track} data-track={t.id}>
              <div className={styles.trackHead}>
                <span className={styles.trackName}>
                  <RoleIcon role={t.role} />
                  {name(t)}
                </span>
                <IconButton label={`Mute ${name(t)}`} title={t.muted ? `Unmute ${name(t)}` : `Mute ${name(t)} (also in the export)`} aria-pressed={t.muted} className={styles.toggle} onClick={() => toggle(t, "muted")}>
                  {t.muted ? <VolumeX size={16} /> : <Volume2 size={16} />}
                </IconButton>
                <IconButton label={`Solo ${name(t)}`} title={t.soloed ? `Stop soloing ${name(t)}` : `Solo ${name(t)} (listening only, not in the export)`} aria-pressed={t.soloed} className={styles.toggle} onClick={() => toggle(t, "soloed")}>
                  <Headphones size={16} />
                </IconButton>
              </div>
              <Fader label={`${name(t)} level`} />
              <Meter db={trackPeaks.get(t.id)} label={`${name(t)} meter`} />
            </div>
          ))}
        </div>
        <div className={styles.section + " " + styles.master}>
          <h3 className={styles.sectionTitle}>Master</h3>
          <Fader label="Master level" />
          <div className={styles.masterMeters}>
            <Meter db={master[0]} label="Master meter, left" />
            <Meter db={master[1]} label="Master meter, right" />
            <div className={styles.scale} aria-hidden>
              {[-48, -36, -24, -12, 0].map((d) => (
                <span key={d}>{d}</span>
              ))}
            </div>
          </div>
          <p className={styles.peak}>
            <span className={styles.peakLabel}>Peak</span>
            <span className={styles.peakValue} data-clipping={clipping || undefined}>
              {peak === null || !Number.isFinite(peak) ? "–" : `${peak > 0 ? "+" : ""}${peak.toFixed(1)} dBFS`}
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
