import { useRef, useState } from "react";
import { X } from "lucide-react";
import { Button } from "../../components/Button";
import type { Frames, Sequence, Track } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { clock } from "../timeline/names";
import { isAudioTrack } from "../timeline/trackStyle";
import timeline from "../timeline/Timeline.module.css";
import { clampDb, dbText, FEW_SOUNDS, formatDb, soundName, useMeters } from "./levels";
import { Level, Meter } from "./Strip";
import styles from "./Mixer.module.css";

/** How long the peak holds its highest value before it follows the level down again. */
const PEAK_HOLD_MS = 1500;

/** The loudest moment past 0 dBFS that was played: where, and by how much. It stays until it is cleared or made to fit. */
export interface Loud {
  at: Frames;
  by: number;
}

const list = (names: string[]) => (names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)!}`);

/** The timeline's bar while the mixer is open: what is being heard, and what helps then. */
export function MixerBar({ seq, loud, setLoud }: { seq: Sequence; loud: Loud | null; setLoud: (loud: Loud | null) => void }) {
  const api = useEditorApi();
  const sound = seq.tracks.filter(isAudioTrack);
  const names = (of: Track[]) => list(of.map((t) => soundName(t, sound)));
  const alone = sound.filter((t) => t.soloed);
  const muted = sound.filter((t) => t.muted);
  const many = sound.length > FEW_SOUNDS;
  const master = seq.masterGainDb ?? 0;
  const levelled = sound.filter((t) => (t.gainDb ?? 0) !== 0);
  const edit = api.getState().edit;
  const playAll = () => void edit({ type: "batch", ops: alone.map((t) => ({ type: "track" as const, trackId: t.id, patch: { soloed: false } })) }, "Playing every track", "Stop soloing");
  const reset = () =>
    void edit(
      { type: "batch", ops: [...levelled.map((t) => ({ type: "track" as const, trackId: t.id, patch: { gainDb: 0 } })), ...(master !== 0 ? [{ type: "master" as const, gainDb: 0 }] : [])] },
      "Levels reset",
      "Reset levels",
    );
  // Down to the next half dB that fits.
  const fitting = loud ? clampDb(Math.floor((master - loud.by) * 2) / 2) : 0;
  return (
    <div className={timeline.toolbar} role="toolbar" aria-label="Audio mixer" data-mixer>
      <h2 className={styles.title}>Mixer</h2>
      <span className={styles.says} role="status" data-count={(many && !loud && !alone.length) || undefined}>
        {loud
          ? `Too loud at ${clock(loud.at, seq.fps)}, by ${loud.by.toFixed(1)} dB. It will crackle.`
          : alone.length
            ? `Playing ${names(alone)} alone. Exports keep every track.`
            : many
              ? `${sound.length} tracks`
              : muted.length
                ? `${names(muted)} ${muted.length === 1 ? "is" : "are"} muted here and in exports.`
                : sound.length === 0
                  ? "No sound tracks yet."
                  : null}
      </span>
      {loud ? (
        <>
          <Button variant="quiet" onClick={() => api.getState().seek(loud.at)}>
            Go there
          </Button>
          <Button
            onClick={() => {
              setLoud(null);
              void edit({ type: "master", gainDb: fitting }, `Master level ${formatDb(fitting)} dB`, "Set master level");
            }}
          >
            Lower the film to fit
          </Button>
        </>
      ) : alone.length ? (
        <Button variant="quiet" onClick={playAll}>
          Play all
        </Button>
      ) : null}
      {!loud && !alone.length && (
        <Button variant="quiet" disabled={levelled.length === 0 && master === 0} onClick={reset} title="Set every track and the whole film back to 0 dB">
          Reset levels
        </Button>
      )}
      <Button onClick={() => api.getState().setMixerOpen(false)}>Done</Button>
    </div>
  );
}

/** The whole film's level, at the foot of the heads: two meters, and the highest peak of the last moments. */
export function MasterStrip({ seq, width, loud, setLoud }: { seq: Sequence; width: number; loud: Loud | null; setLoud: (loud: Loud | null) => void }) {
  const api = useEditorApi();
  const playing = useEditor((s) => s.playing);
  const [peak, setPeak] = useState<string | null>(null);
  const held = useRef<{ db: number; at: number } | null>(null);
  useMeters(({ master }) => {
    if (!master.length) return setPeak(null);
    const now = performance.now();
    const db = Math.max(...master);
    if (!held.current || db >= held.current.db || now - held.current.at > PEAK_HOLD_MS) held.current = { db, at: now };
    const at = held.current.db;
    // The same text renders nothing.
    setPeak(Number.isFinite(at) ? dbText(Math.round(at * 10) / 10) : null);
    const by = Math.ceil(db * 10) / 10;
    if (playing && by > 0 && by > (loud?.by ?? 0)) setLoud({ at: api.getState().frame, by });
  });
  return (
    <div className={styles.master} style={{ width: width - 16 }}>
      <div className={styles.strip}>
        <span className={styles.name}>Whole film</span>
        <Level label="Master level" db={seq.masterGainDb ?? 0} onCommit={(db) => void api.getState().edit({ type: "master", gainDb: db }, `Master level ${formatDb(db)} dB`, "Set master level")}>
          <Meter label="Master meter, left" of={(r) => r.master[0]} />
          <Meter label="Master meter, right" of={(r) => r.master[1]} />
        </Level>
        {loud ? (
          <button type="button" className={styles.loud} title="Clear the peak" aria-label={`Peak +${loud.by.toFixed(1)} dBFS. Clear it`} onClick={() => setLoud(null)}>
            +{loud.by.toFixed(1)}
            <X size={13} aria-hidden />
          </button>
        ) : (
          <span className={styles.peak} title="The highest level of the last moments, in dBFS">
            Peak {peak ?? "–"}
          </span>
        )}
      </div>
    </div>
  );
}
