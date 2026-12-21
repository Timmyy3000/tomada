import { memo, useState, type KeyboardEvent, type PointerEvent } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import type { EditOp } from "../../domain/edits";
import { isEffectProp, keyframesOf } from "../../domain/properties";
import { formatCompact } from "../../domain/time";
import type { Clip, Id, Keyframe, KeyProp, Sequence, Track } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./KeyLanes.module.css";

/*
 * Keyframe lanes under a picture track (17G/H). The track's disclosure opens one lane per animated property, only
 * those animated. Lines are time, not a value graph. A diamond selects its key (Properties follows); dragging it
 * retimes the key and keeps its value, one edit per drag. Nothing here reads the playhead.
 */

export const LANE_HEIGHT = 36;

/** A lane: Position's X and Y keys move together, so they share one. */
interface Lane {
  props: KeyProp[];
  label: string;
  unit: string;
}

const ORDER: Lane[] = [
  { props: ["x", "y"], label: "Position", unit: " px" },
  { props: ["scale"], label: "Scale", unit: "%" },
  { props: ["rotation"], label: "Rotation", unit: "°" },
  { props: ["opacity"], label: "Opacity", unit: "%" },
];

const onTrack = (seq: Sequence, track: Track) => seq.clips.filter((c) => c.trackId === track.id);

/** The lanes a track has: its clips' animated properties, in Properties' order, then each Blur's radius. */
export function lanesOf(seq: Sequence, track: Track): Lane[] {
  const clips = onTrack(seq, track);
  const keyed = (p: KeyProp) => clips.some((c) => keyframesOf(c, p).length > 0);
  const fx = [...new Set(clips.flatMap((c) => Object.keys(c.keyframes ?? {}).filter((p) => isEffectProp(p as KeyProp) && keyed(p as KeyProp))))] as KeyProp[];
  return [...ORDER.filter((l) => keyed(l.props[0]!)), ...fx.map((p) => ({ props: [p], label: "Blur · Radius", unit: " px" }))];
}

/** Room the open lanes take under a track, for Timeline's row layout; 0 when closed or not animated. */
export const keyLanesHeight = (seq: Sequence, track: Track, open: Id[]) => (open.includes(track.id) ? lanesOf(seq, track).length * LANE_HEIGHT : 0);

/** The track header's disclosure, shown only on a track with animated clips. */
export const KeyLanesToggle = memo(function KeyLanesToggle({ seq, track }: { seq: Sequence; track: Track }) {
  const api = useEditorApi();
  const open = useEditor((s) => s.keyLanes.includes(track.id));
  if (!lanesOf(seq, track).length) return null;
  return (
    <button
      type="button"
      className={styles.toggle}
      aria-expanded={open}
      aria-label={`${open ? "Hide" : "Show"} keyframes on ${track.ref}`}
      title={`${open ? "Hide" : "Show"} keyframes`}
      onClick={() => api.getState().toggleKeyLanes(track.id)}
    >
      {open ? <ChevronDown size={14} aria-hidden /> : <ChevronRight size={14} aria-hidden />}
    </button>
  );
});

/** The open lanes, drawn under the track's row: `top` is the row's height. */
export const KeyLanes = memo(function KeyLanes({ seq, track, top, ppf, width, headerWidth }: { seq: Sequence; track: Track; top: number; ppf: number; width: number; headerWidth: number }) {
  const open = useEditor((s) => s.keyLanes.includes(track.id));
  const selected = useEditor((s) => s.selectedKey);
  if (!open) return null;
  const lanes = lanesOf(seq, track);
  const clips = onTrack(seq, track);
  return (
    <div className={styles.lanes} style={{ top, height: lanes.length * LANE_HEIGHT }} role="group" aria-label={`Keyframes on ${track.ref}`}>
      {lanes.map((lane) => {
        const picked = !!selected && lane.props.includes(selected.prop);
        return (
          <div key={lane.props[0]} className={styles.lane} data-picked={picked || undefined}>
            <span className={styles.label} style={{ width: headerWidth }}>
              {lane.label}
            </span>
            <div className={styles.track} style={{ left: headerWidth, width }}>
              {clips.map((c) => (
                <ClipKeys key={c.id} clip={c} lane={lane} ppf={ppf} fps={seq.fps} locked={!!track.locked} selectedAt={picked && selected!.clipId === c.id ? selected!.at : null} />
              ))}
            </div>
          </div>
        );
      })}
    </div>
  );
});

function ClipKeys({ clip, lane, ppf, fps, locked, selectedAt }: { clip: Clip; lane: Lane; ppf: number; fps: number; locked: boolean; selectedAt: number | null }) {
  const keys = keyframesOf(clip, lane.props[0]!);
  // The key being dragged and where it is now; saved once, on release.
  const [drag, setDrag] = useState<{ from: number; at: number; x: number; moved: boolean } | null>(null);
  const api = useEditorApi();
  if (!keys.length) return <span className={styles.base} style={{ left: clip.start * ppf, width: clip.duration * ppf }} aria-hidden />;
  const where = (k: Keyframe) => (drag?.from === k.at ? drag.at : k.at);
  const ats = keys.map(where);
  const when = (at: number) => formatCompact(clip.start + at, fps);
  const valueText = (k: Keyframe) =>
    lane.props.length === 2 ? `${keyframesOf(clip, "x").find((x) => x.at === k.at)?.value ?? 0}, ${keyframesOf(clip, "y").find((y) => y.at === k.at)?.value ?? 0} px` : `${Math.round(k.value)}${lane.unit}`;
  const select = (at: number) => {
    api.getState().selectClips([clip.id]);
    api.getState().selectKey({ clipId: clip.id, prop: lane.props[0]!, at });
  };
  const move = async (from: number, to: number) => {
    if (to === from) return;
    if (keys.some((k) => k.at === to)) return api.getState().notify(`There's already a ${lane.label} keyframe at ${when(to)}.`);
    const ops: EditOp[] = lane.props.map((prop) => ({ type: "moveKeyframe", clipId: clip.id, prop, from, to }));
    const ok = await api.getState().edit(ops.length === 1 ? ops[0]! : { type: "batch", ops }, `Moved the ${lane.label} keyframe to ${when(to)}`, `Move ${lane.label} keyframe`);
    if (ok) select(to);
  };
  const clampAt = (at: number) => Math.min(clip.duration - 1, Math.max(0, at));

  const down = (k: Keyframe) => (e: PointerEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    select(k.at);
    if (locked) return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    setDrag({ from: k.at, at: k.at, x: e.clientX, moved: false });
  };
  const moveTo = (e: PointerEvent<HTMLElement>) => {
    if (!drag) return;
    const at = clampAt(drag.from + Math.round((e.clientX - drag.x) / ppf));
    if (at !== drag.at || !drag.moved) setDrag({ ...drag, at, moved: drag.moved || e.clientX !== drag.x });
  };
  const up = (e: PointerEvent<HTMLElement>) => {
    if (!drag) return;
    const at = clampAt(drag.from + Math.round((e.clientX - drag.x) / ppf));
    setDrag(null);
    // A press without a move is a click: the playhead goes to the key, as Properties' previous / next do.
    if (!drag.moved) api.getState().seek(clip.start + drag.from);
    else void move(drag.from, at);
  };
  const key = (k: Keyframe) => (e: KeyboardEvent<HTMLElement>) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    e.stopPropagation();
    if (!locked) void move(k.at, clampAt(k.at + (e.key === "ArrowLeft" ? -1 : 1)));
  };

  const first = Math.min(...ats);
  const last = Math.max(...ats);
  return (
    <>
      <span className={styles.base} style={{ left: clip.start * ppf, width: clip.duration * ppf }} aria-hidden />
      <span className={styles.span} style={{ left: (clip.start + first) * ppf, width: (last - first) * ppf }} aria-hidden />
      {keys.map((k) => {
        const at = where(k);
        const on = drag?.from === k.at || selectedAt === k.at;
        return (
          <span key={k.at} className={styles.keyWrap} style={{ left: (clip.start + at) * ppf }}>
            {on && (
              <span className={styles.tip} aria-hidden>
                {when(at)} · {valueText(k)}
              </span>
            )}
            <span
              role="slider"
              tabIndex={0}
              className={styles.key}
              data-selected={on || undefined}
              aria-label={`${lane.label} keyframe at ${when(k.at)}`}
              aria-valuemin={0}
              aria-valuemax={clip.duration - 1}
              aria-valuenow={at}
              aria-valuetext={`${when(at)}, ${valueText(k)}`}
              aria-disabled={locked || undefined}
              onPointerDown={down(k)}
              onPointerMove={moveTo}
              onPointerUp={up}
              onPointerCancel={() => setDrag(null)}
              onKeyDown={key(k)}
              onFocus={() => selectedAt !== k.at && select(k.at)}
            />
          </span>
        );
      })}
    </>
  );
}
