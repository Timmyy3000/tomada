import { Headphones, Volume2, VolumeX } from "lucide-react";
import { isAudible, staleSolo } from "../../domain/edits";
import type { Sequence, Track } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { isAudioTrack } from "../timeline/trackStyle";
import { formatDb, soundName } from "./levels";
import { Level, Meter } from "./Strip";
import styles from "./Mixer.module.css";

/** A sound track's level in its own head while the mixer is open: beside its sound, after its kind. Mute is saved and is in the export; solo is for listening only. */
export function TrackStrip({ seq, track: t }: { seq: Sequence; track: Track }) {
  const api = useEditorApi();
  const name = soundName(t, seq.tracks.filter(isAudioTrack));
  const toggle = (key: "muted" | "soloed") => {
    // A stale stored solo (see Track.storedSolo): a click clears it in the engine.
    const stale = key === "soloed" && staleSolo(t);
    const on = stale ? false : !t[key];
    const [done, doing] = stale
      ? ["Cleared the stored solo on", "Clear the stored solo on"]
      : key === "muted" ? (on ? ["Muted", "Mute"] : ["Unmuted", "Unmute"]) : on ? ["Soloed", "Solo"] : ["Stopped soloing", "Stop soloing"];
    void api.getState().edit({ type: "track", trackId: t.id, patch: { [key]: on } }, `${done} ${t.ref}`, `${doing} ${t.ref}`);
  };
  return (
    <div className={`${styles.strip} ${styles.inHead}`} data-quiet={!isAudible(seq, t.id) || undefined} data-track={t.id}>
      <span className={styles.name} title={name} data-numbered={name.endsWith(t.ref) || undefined}>
        {name}
      </span>
      <Level label={`${name} level`} db={t.gainDb ?? 0} onCommit={(db) => api.getState().edit({ type: "track", trackId: t.id, patch: { gainDb: db } }, `${name} level ${formatDb(db)} dB`, `Set ${name} level`)}>
        <Meter label={`${name} meter`} of={(r) => r.tracks.get(t.id)} />
      </Level>
      <span className={styles.tools}>
        <button type="button" className={styles.toggle} aria-label={`Mute ${name}`} title={t.muted ? `Unmute ${name}` : `Mute ${name} (also in the export)`} aria-pressed={t.muted} onClick={() => toggle("muted")}>
          {t.muted ? <VolumeX size={15} aria-hidden /> : <Volume2 size={15} aria-hidden />}
        </button>
        <button
          type="button"
          className={styles.toggle}
          data-solo
          aria-label={`Solo ${name}`}
          title={staleSolo(t) ? "Stored solo, not applied" : t.soloed ? `Stop soloing ${name}` : `Solo ${name} (listening only, not in the export)`}
          aria-pressed={t.soloed}
          data-stale={staleSolo(t) ? "" : undefined}
          onClick={() => toggle("soloed")}
        >
          <Headphones size={15} aria-hidden />
        </button>
      </span>
    </div>
  );
}
