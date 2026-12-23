import { memo, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { ChevronRight } from "lucide-react";
import { keyframesOf, retimeRange, sameTarget, targetKey } from "../../domain/properties";
import { PointerReadout } from "../../components/PointerReadout";
import { formatCompact } from "../../domain/time";
import type { Clip, Id, Keyframe, KeyTarget, KeyValue, Sequence, Track } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { clipTarget } from "../agent/references";
import { clock } from "../timeline/names";
import { MAX_ZOOM } from "../timeline/timelineMath";
import timeline from "../timeline/Timeline.module.css";
import styles from "./KeyLanes.module.css";

/*
 * Keyframe lanes under a picture track (17G/H). The track's disclosure opens one lane per animated property, only
 * those animated. Lines are time, not a value graph. A diamond selects its key (Properties follows); dragging it
 * retimes the key and keeps its value, one edit per drag. Nothing here reads the playhead.
 */

/** A lane, and the gap over it. */
export const LANE_HEIGHT = 28;

/** Keys nearer to each other than this (px) can't be told apart: this many in a row or more show as one band. */
const CROWDED = 10;
const BAND = 4;

/** A lane: one animated property, in the contract's tagged form. */
interface Lane {
  target: KeyTarget;
  label: string;
  /** On its head, where that is shorter. */
  short?: string;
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
  return [...ORDER.filter((l) => keyed(l.target)), ...[...radii.values()].map((k) => ({ target: k, label: "Blur · Radius", short: "Blur", unit: " px" }))];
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
      className={timeline.arrow}
      aria-expanded={open}
      aria-label={`${open ? "Hide" : "Show"} keyframes on ${track.ref}`}
      title={`${open ? "Hide" : "Show"} keyframes`}
      onClick={() => api.getState().toggleKeyLanes(track.id)}
    >
      <ChevronRight size={12} aria-hidden />
    </button>
  );
});

/** The open lanes, drawn under the track's row: `top` is the row's height. */
export const KeyLanes = memo(function KeyLanes({ seq, track, top, ppf, width, headerWidth }: { seq: Sequence; track: Track; top: number; ppf: number; width: number; headerWidth: number }) {
  const api = useEditorApi();
  const open = useEditor((s) => s.keyLanes.includes(track.id));
  const selected = useEditor((s) => s.selectedKey);
  if (!open) return null;
  const lanes = lanesOf(seq, track);
  const clips = onTrack(seq, track);
  // While something is picked for the agent, a clip's keyframes stand for the clip: none of them takes the press itself.
  const pick = (e: PointerEvent<HTMLElement>) => {
    const s = api.getState();
    if (!s.picking || e.button !== 0) return;
    e.preventDefault();
    const at = (e.clientX - e.currentTarget.getBoundingClientRect().left) / ppf;
    const clip = clips.find((c) => c.start <= at && at < c.start + c.duration);
    if (clip) s.completePick(clipTarget(s.project!, clip));
  };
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
            <span className={styles.label} style={{ width: headerWidth }} title={lane.short && lane.label}>
              {lane.short ?? lane.label}
            </span>
            <div className={styles.track} style={{ left: headerWidth, width }} onPointerDown={pick}>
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
  const [drag, setDrag] = useState<{ from: number; at: number; x: number; moved: boolean; px: number; py: number } | null>(null);
  const api = useEditorApi();
  // As close as it goes: the keys are drawn one by one however near they are, or nothing would reach them.
  const closest = useEditor((s) => s.zoom >= MAX_ZOOM);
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
  if (!keys.length) return null;
  const where = (k: Keyframe<KeyValue>) => (drag?.from === k.at ? drag.at : k.at);
  const when = (at: number) => formatCompact(clip.start + at, fps);
  const valueText = ({ value }: Keyframe<KeyValue>) => (typeof value === "number" ? `${Math.round(value)}${lane.unit}` : `${Math.round(value.x)}, ${Math.round(value.y)}${lane.unit}`);
  const select = (at: number) => {
    api.getState().selectClips([clip.id]);
    api.getState().selectKey({ clipId: clip.id, target: lane.target, at });
  };
  const move = async (from: number, to: number) => {
    if (to === from) return;
    if (keys.some((k) => k.at === to)) return api.getState().notify(`There’s already a ${lane.label} keyframe at ${when(to)}.`);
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
    setDrag({ from: k.at, at: k.at, x: e.clientX, moved: false, px: e.clientX, py: e.clientY });
  };
  const moveTo = (e: PointerEvent<HTMLElement>) => {
    if (!drag) return;
    const next = dragTo(e, drag);
    if (next.moved) setDrag({ ...drag, ...next, px: e.clientX, py: e.clientY });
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

  const bands = closest ? [] : crowds(keys.map((k) => k.at), ppf);
  const banded = (i: number) => bands.some(([a, b]) => i >= a && i <= b);
  const held = drag?.moved ? keys.find((k) => k.at === drag.from) : undefined;
  return (
    <>
      <span className={styles.base} style={{ left: clip.start * ppf, width: clip.duration * ppf - 2 }} aria-hidden />
      {bands.map(([a, b]) => {
        const [from, to] = [keys[a]!.at, keys[b]!.at];
        const label = `${b - a + 1} ${lane.label} keyframes from ${when(from)} to ${when(to)}. Zoom in to see each one`;
        return (
          <button
            key={`band${a}`}
            type="button"
            className={styles.band}
            style={{ left: (clip.start + from) * ppf, width: Math.max(CROWDED, (to - from) * ppf - 2) }}
            aria-label={label}
            title={`${label}.`}
            onClick={(e) => {
              // The zoom keeps the playhead in place: at the key that was pointed at, so that one is in view after it.
              const x = e.detail ? (e.clientX - e.currentTarget.getBoundingClientRect().left) / ppf + from : from;
              const near = keys.slice(a, b + 1).reduce((n, k) => (Math.abs(k.at - x) < Math.abs(n - x) ? k.at : n), from);
              const s = api.getState();
              s.seek(clip.start + near);
              s.setZoom((s.zoom * 2 * CROWDED * (b - a)) / Math.max(1e-6, (to - from) * ppf));
            }}
          />
        );
      })}
      {held && drag && (
        <PointerReadout x={drag.px} y={drag.py} detail={valueText(held)}>
          {clock(clip.start + drag.at, fps)}
        </PointerReadout>
      )}
      {keys.map((k, i) => {
        const at = where(k);
        const on = drag?.from === k.at || selectedAt === k.at;
        // The one in hand stays, over its band.
        if (!on && banded(i)) return null;
        // Keyed by place in time order, not by time, so an arrow-key retime keeps the same element and its focus: a step
        // of one frame can't pass a neighbour (landing on one is refused). A drag may reorder; the pointer doesn't care.
        return (
          <span key={i} className={styles.keyWrap} style={{ left: (clip.start + at) * ppf }}>
            <span
              ref={(el) => void (el && els.current.set(k.at, el))}
              role="slider"
              tabIndex={0}
              className={styles.key}
              data-selected={on || undefined}
              // At the clip's very ends it stays inside.
              data-end={at === 0 ? "first" : at === clip.duration - 1 ? "last" : undefined}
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

/** The runs of keys too near to each other to tell apart, as [first, last]. */
export function crowds(ats: readonly number[], ppf: number): [number, number][] {
  const runs: [number, number][] = [];
  let from = 0;
  for (let i = 1; i <= ats.length; i++) {
    if (i < ats.length && (ats[i]! - ats[i - 1]!) * ppf < CROWDED) continue;
    if (i - from >= BAND) runs.push([from, i - 1]);
    from = i;
  }
  return runs;
}
