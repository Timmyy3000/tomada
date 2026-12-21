import { memo, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { keyframesOf, retimeRange, sameTarget, targetKey } from "../../domain/properties";
import { formatCompact } from "../../domain/time";
import type { Clip, Id, Keyframe, KeyTarget, KeyValue, Sequence, Track } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./KeyLanes.module.css";

/*
 * Keyframe lanes under a picture track (17G/H). The track's disclosure opens one lane per animated property, only
 * those animated. Lines are time, not a value graph. A diamond selects its key (Properties follows); dragging it
 * retimes the key and keeps its value, one edit per drag. Nothing here reads the playhead.
 */

export const LANE_HEIGHT = 36;

/** A lane: one animated property, in the contract's tagged form. */
interface Lane {
  target: KeyTarget;
  label: string;
  unit: string;
}

const ORDER: Lane[] = [
  { target: { property: "position" }, label: "Position", unit: " px" },
  { target: { property: "scale" }, label: "Scale", unit: "%" },
  { target: { property: "rotation" }, label: "Rotation", unit: "°" },
  { target: { property: "opacity" }, label: "Opacity", unit: "%" },
];

const onTrack = (seq: Sequence, track: Track) => seq.clips.filter((c) => c.trackId === track.id);

/** The lanes a track has: its clips' animated properties, in Properties' order, then each Blur's radius. */
export function lanesOf(seq: Sequence, track: Track): Lane[] {
  const clips = onTrack(seq, track);
  const keyed = (t: KeyTarget) => clips.some((c) => keyframesOf(c, t).length > 0);
  const radii = new Map(clips.flatMap((c) => (c.keyframes ?? []).filter((k) => k.property === "effect" && k.keys.length).map((k) => [targetKey(k), k] as const)));
  return [...ORDER.filter((l) => keyed(l.target)), ...[...radii.values()].map((k) => ({ target: k, label: "Blur · Radius", unit: " px" }))];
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
    <div
      className={styles.lanes}
      style={{ top, height: lanes.length * LANE_HEIGHT }}
      role="group"
      aria-label={`Keyframes on ${track.ref}`}
      // Takes focus from code only, when a lane's last key goes; Delete here has nothing to remove and never reaches
      // the clip. A click on a label or blank lane never focuses it (a diamond still takes focus), so Delete after
      // one still deletes the selected clip. Preventing the mousedown also keeps the old focus, so it is dropped by
      // hand: a click here then acts like a click on empty space, and Delete can't reach a diamond or a field.
      tabIndex={-1}
      onMouseDown={(e) => {
        if ((e.target as HTMLElement).closest("[role=slider]")) return;
        e.preventDefault();
        (document.activeElement as HTMLElement | null)?.blur();
      }}
      onKeyDown={(e) => {
        if (e.target === e.currentTarget && (e.key === "Delete" || e.key === "Backspace")) e.preventDefault();
      }}
    >
      {lanes.map((lane) => {
        const picked = !!selected && sameTarget(lane.target, selected.target);
        return (
          <div key={targetKey(lane.target)} className={styles.lane} data-picked={picked || undefined}>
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
  const keys = keyframesOf(clip, lane.target);
  // The key being dragged and where it is now; saved once, on release.
  const [drag, setDrag] = useState<{ from: number; at: number; x: number; moved: boolean } | null>(null);
  const api = useEditorApi();
  // Diamonds are keyed by place in time order. A drag that reorders keys leaves focus on the diamond now holding
  // another key, so focus follows the moved key to its new place once the edit lands.
  const els = useRef(new Map<number, HTMLElement>());
  const [follow, setFollow] = useState<number | null>(null);
  useEffect(() => {
    if (follow === null) return;
    els.current.get(follow)?.focus();
    setFollow(null);
  }, [follow, clip]);
  // Filled again by the diamonds' refs on every commit: their callbacks are new each render.
  els.current.clear();
  if (!keys.length) return <span className={styles.base} style={{ left: clip.start * ppf, width: clip.duration * ppf }} aria-hidden />;
  const where = (k: Keyframe<KeyValue>) => (drag?.from === k.at ? drag.at : k.at);
  const ats = keys.map(where);
  const when = (at: number) => formatCompact(clip.start + at, fps);
  const valueText = ({ value }: Keyframe<KeyValue>) => (typeof value === "number" ? `${Math.round(value)}${lane.unit}` : `${Math.round(value.x)}, ${Math.round(value.y)}${lane.unit}`);
  const select = (at: number) => {
    api.getState().selectClips([clip.id]);
    api.getState().selectKey({ clipId: clip.id, target: lane.target, at });
  };
  const move = async (from: number, to: number) => {
    if (to === from) return;
    if (keys.some((k) => k.at === to)) return api.getState().notify(`There's already a ${lane.label} keyframe at ${when(to)}.`);
    const focused = els.current.get(from) === document.activeElement;
    const ok = await api.getState().edit({ type: "moveKeyframe", clipId: clip.id, target: lane.target, from, to }, `Moved the ${lane.label} keyframe to ${when(to)}`, `Move ${lane.label} keyframe`);
    if (!ok) return;
    select(to);
    if (focused) setFollow(to);
  };
  // A key kept outside the clip may move toward it, not further out: clamped only on the side it would cross.
  const clampAt = (from: number, at: number) => retimeRange(clip, from, at);
  const dragTo = (e: PointerEvent<HTMLElement>, d: NonNullable<typeof drag>) => {
    const delta = Math.round((e.clientX - d.x) / ppf);
    return { at: delta ? clampAt(d.from, d.from + delta) : d.from, moved: d.moved || delta !== 0 };
  };

  const down = (k: Keyframe<KeyValue>) => (e: PointerEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    select(k.at);
    if (locked) return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    setDrag({ from: k.at, at: k.at, x: e.clientX, moved: false });
  };
  const moveTo = (e: PointerEvent<HTMLElement>) => {
    if (!drag) return;
    const next = dragTo(e, drag);
    if (next.at !== drag.at || next.moved !== drag.moved) setDrag({ ...drag, ...next });
  };
  const up = (e: PointerEvent<HTMLElement>) => {
    if (!drag) return;
    const { at, moved } = dragTo(e, drag);
    setDrag(null);
    // A press that moves less than a frame is a click: the playhead goes to the key, as Properties' previous / next do.
    if (!moved) api.getState().seek(clip.start + drag.from);
    else void move(drag.from, at);
  };
  const key = (k: Keyframe<KeyValue>) => (e: KeyboardEvent<HTMLElement>) => {
    const remove = e.key === "Delete" || e.key === "Backspace";
    if (!remove && e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    // Handled here, so the timeline's Delete never takes the clip with it.
    e.preventDefault();
    e.stopPropagation();
    if (locked) return;
    if (remove) {
      // A held key would take every key in the lane, one undo step each.
      if (e.repeat) return;
      // The diamonds are keyed by index, so the focused one may unmount: focus and selection go to the next key
      // (or the one before), else to the lanes, so focus never falls to the page where Delete takes the clip.
      const i = keys.indexOf(k);
      const next = keys[i + 1] ?? keys[i - 1];
      const focused = e.currentTarget === document.activeElement;
      const lanes = e.currentTarget.closest<HTMLElement>("[role=group]");
      void api
        .getState()
        .edit({ type: "keyframe", clipId: clip.id, target: lane.target, at: k.at, remove: true }, `Removed the ${lane.label} keyframe at ${when(k.at)}`, `Remove ${lane.label} keyframe`)
        .then((ok) => {
          if (!ok) return;
          if (next) {
            select(next.at);
            if (focused) setFollow(next.at);
          } else {
            api.getState().selectKey(null);
            if (focused) lanes?.focus();
          }
        });
      return;
    }
    void move(k.at, clampAt(k.at, k.at + (e.key === "ArrowLeft" ? -1 : 1)));
  };

  // The line between keys stays on the clip; a key outside it (kept after a trim) shows dimmed where it is.
  const first = Math.max(0, Math.min(...ats));
  const last = Math.min(clip.duration - 1, Math.max(...ats));
  return (
    <>
      <span className={styles.base} style={{ left: clip.start * ppf, width: clip.duration * ppf }} aria-hidden />
      {last > first && <span className={styles.span} style={{ left: (clip.start + first) * ppf, width: (last - first) * ppf }} aria-hidden />}
      {keys.map((k, i) => {
        const at = where(k);
        const on = drag?.from === k.at || selectedAt === k.at;
        // Keyed by place in time order, not by time, so an arrow-key retime keeps the same element and its focus: a step
        // of one frame can't pass a neighbour (landing on one is refused). A drag may reorder; the pointer doesn't care.
        return (
          <span key={i} className={styles.keyWrap} style={{ left: (clip.start + at) * ppf }}>
            {on && (
              <span className={styles.tip} aria-hidden>
                {when(at)} · {valueText(k)}
              </span>
            )}
            <span
              ref={(el) => void (el && els.current.set(k.at, el))}
              role="slider"
              tabIndex={0}
              className={styles.key}
              data-selected={on || undefined}
              data-outside={at < 0 || at >= clip.duration || undefined}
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
