import { useRef, useState } from "react";
import { X } from "lucide-react";
import { Button } from "../../components/Button";
import type { Frames, Id, Sequence, Track } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { AgentLine } from "../timeline/AgentMarks";
import { clock } from "../timeline/names";
import { isAudioTrack } from "../timeline/trackStyle";
import timeline from "../timeline/Timeline.module.css";
import { clampDb, dbText, FEW_SOUNDS, formatDb, soundName, useMeters } from "./levels";
import { Level, Meter } from "./Strip";
import styles from "./Mixer.module.css";

/** How long the peak holds its highest value before it follows the level down again. */
const PEAK_HOLD_MS = 1500;

/**
 * After an edit, or when something else begins to play, the meters still hold the sound of before: their window is 43 ms
 * long and a level takes a few to settle. What they read this soon says nothing about the film as it is now.
 */
const SETTLE_MS = 200;

/** The loudest moment past 0 dBFS that the timeline played: where, by how much, and what of the film it was measured on. */
export interface Loud {
  at: Frames;
  by: number;
  project: Id;
  seq: Sequence;
  /** The whole film's level then, in dB. */
  master: number;
}

/** What was measured, as long as the film is still the one it was measured on: any edit, or another project, ends it. */
export const stillLoud = (loud: Loud | null, project: Id, seq: Sequence) => (loud && loud.project === project && loud.seq === seq ? loud : null);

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
  // Down to the next half dB that fits what was measured, and never up.
  const fitting = loud ? Math.min(master, clampDb(Math.floor((loud.master - loud.by) * 2) / 2)) : 0;
  const [lowering, setLowering] = useState(false);
  const lower = async (of: Loud) => {
    setLowering(true);
    // Refused, the warning stands: nothing has changed.
    if (await edit({ type: "master", gainDb: fitting }, `Master level ${formatDb(fitting)} dB`, "Set master level", of.project)) setLoud(null);
    setLowering(false);
  };
  const goTo = (at: Frames) => {
    if (api.getState().playTarget === "source") api.getState().backToTimeline();
    api.getState().seek(at);
  };
  return (
    <div className={timeline.toolbar} role="toolbar" aria-label="Audio mixer" data-mixer>
      <h2 className={styles.title}>Mixer</h2>
      <AgentLine fps={seq.fps} />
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
          <Button variant="quiet" onClick={() => goTo(loud.at)}>
            Go there
          </Button>
          <Button disabled={lowering} onClick={() => void lower(loud)}>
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
  const [peak, setPeak] = useState<string | null>(null);
  const held = useRef<{ db: number; at: number } | null>(null);
  /** What the timeline plays, and since when: null while it doesn't. */
  const heard = useRef<{ seq: Sequence; since: number } | null>(null);
  useMeters(({ master }) => {
    if (!master.length) return setPeak(null);
    const now = performance.now();
    const db = Math.max(...master);
    if (!held.current || db >= held.current.db || now - held.current.at > PEAK_HOLD_MS) held.current = { db, at: now };
    const at = held.current.db;
    // The same text renders nothing.
    setPeak(Number.isFinite(at) ? dbText(Math.round(at * 10) / 10) : null);
    const by = Math.ceil(db * 10) / 10;
    // A file played from Media has nothing to do with the film's level.
    const s = api.getState();
    const film = s.playing && s.playTarget === "timeline" ? s.project : null;
    if (!film) return void (heard.current = null);
    if (heard.current?.seq !== film.sequence) heard.current = { seq: film.sequence, since: now };
    if (now - heard.current.since < SETTLE_MS || by <= (stillLoud(loud, film.id, film.sequence)?.by ?? 0)) return;
    setLoud({ at: s.frame, by, project: film.id, seq: film.sequence, master: film.sequence.masterGainDb ?? 0 });
  });
  return (
    <div className={styles.master} style={{ width: width - 16 }}>
      <div className={styles.strip}>
        <span className={styles.name}>Whole film</span>
        <Level label="Master level" db={seq.masterGainDb ?? 0} onCommit={(db) => api.getState().edit({ type: "master", gainDb: db }, `Master level ${formatDb(db)} dB`, "Set master level")}>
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
