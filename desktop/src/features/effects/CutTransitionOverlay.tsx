import { memo, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent, type RefObject } from "react";
import { Plus } from "lucide-react";
import { PointerReadout } from "../../components/PointerReadout";
import { formatCompact, framesText } from "../../domain/time";
import { cutsOn, transitionProblem, transitionsOf, type Cut } from "../../domain/transitions";
import type { Id, Sequence, Transition } from "../../domain/types";
import { useLayout } from "../../app/layout/store";
import type { ClipHandlers } from "../timeline/ClipView";
import { closedPart } from "../timeline/partEdits";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./CutTransitionOverlay.module.css";

/**
 * Transitions on one picture track's lane (17C/D/I): a + on each bare cut, shown on hover or keyboard
 * focus, and each dissolve as a bar across its cut. The bar selects it; each edge drags on its own (the
 * viewer follows, one edit when the drag ends) or steps a frame with the arrow keys. The lead's Timeline
 * mounts it inside a track's lane, after the clips. Memoised: none of its props change on playback ticks.
 */
export const CutTransitionOverlay = memo(function CutTransitionOverlay({ seq, trackId, ppf, on }: { seq: Sequence; trackId: Id; ppf: number; on?: RefObject<ClipHandlers> }) {
  const api = useEditorApi();
  const selectedCut = useEditor((s) => s.selectedCut);
  const selectedId = useEditor((s) => s.selectedTransitionId);
  const preview = useEditor((s) => s.transitionPreview);
  const track = seq.tracks.find((t) => t.id === trackId);
  const cuts = cutsOn(seq, trackId);
  if (!track || cuts.length === 0) return null;
  const list = transitionsOf(seq);
  const at = (cut: Cut) => formatCompact(cut.at, seq.fps);

  return (
    <>
      {cuts.map((cut) => {
        const t = list.find((x) => x.from === cut.from && x.to === cut.to);
        if (t) return <Bar key={t.id} seq={seq} cut={cut} transition={t} ppf={ppf} selected={t.id === selectedId} locked={!!track.locked} />;
        const previewing = preview && preview.from === cut.from && preview.to === cut.to ? preview : null;
        const picked = selectedCut?.from === cut.from && selectedCut.to === cut.to;
        return (
          <div key={`${cut.from}>${cut.to}`} className={styles.zone} style={{ left: cut.at * ppf }} data-picked={picked || undefined}>
            {previewing && <span className={styles.ghost} style={{ left: -previewing.before * ppf, width: (previewing.before + previewing.after) * ppf }} aria-hidden />}
            {!track.locked && (
              <AddAt
                label={`Add a transition at ${at(cut)}`}
                onAdd={() => {
                  api.getState().selectCut({ from: cut.from, to: cut.to });
                  api.getState().setRailTool("transitions");
                  // The library may be closed, or behind another tab.
                  useLayout.getState().focusPanel("media");
                }}
                onPull={(down, left) => {
                  const clip = seq.clips.find((c) => c.id === (left ? cut.from : cut.to));
                  const s = api.getState();
                  // Only where a clip's own ends can be taken hold of: not in a group that is closed, with the razor or with a key that adds to the selection.
                  if (!clip || s.tool !== "select" || down.shiftKey || down.ctrlKey || down.metaKey || closedPart(seq, s.openedPart, clip.group) !== null) return false;
                  on?.current.trim(down, clip, left ? "end" : "start");
                  return true;
                }}
              />
            )}
          </div>
        );
      })}
    </>
  );
});

/** How far a press on the + may wander and still be a click, in px. */
const STILL = 4;

/**
 * The + on a cut. It lies over the ends of both clips, where people take hold of one to make it shorter: so a pull from
 * it is that, of the clip it goes into.
 */
function AddAt({ label, onAdd, onPull }: { label: string; onAdd: () => void; /** False where there is nothing to pull: then the press is a click still. */ onPull: (down: PointerEvent<HTMLElement>, left: boolean) => boolean }) {
  const pulled = useRef(false);
  const onPointerDown = (down: PointerEvent<HTMLElement>) => {
    pulled.current = false;
    if (down.button !== 0) return;
    const stop = new AbortController();
    const { signal } = stop;
    window.addEventListener(
      "pointermove",
      (e) => {
        const by = e.clientX - down.clientX;
        if (Math.abs(by) < STILL) return;
        stop.abort();
        pulled.current = onPull(down, by < 0);
      },
      { signal },
    );
    for (const end of ["pointerup", "pointercancel"]) window.addEventListener(end, () => stop.abort(), { signal });
  };
  const onClick = (e: MouseEvent) => {
    // The click that ends a pull. One by a key has no press count, and is meant.
    const ends = pulled.current && e.detail !== 0;
    pulled.current = false;
    if (!ends) onAdd();
  };
  return (
    <button type="button" className={styles.plus} aria-label={label} title={label} onPointerDown={onPointerDown} onClick={onClick}>
      <Plus size={15} />
    </button>
  );
}

type Edge = "before" | "after";

function Bar({ seq, cut, transition: t, ppf, selected, locked }: { seq: Sequence; cut: Cut; transition: Transition; ppf: number; selected: boolean; locked: boolean }) {
  const api = useEditorApi();
  // The sides while an edge is dragged; saved once, when it ends.
  const [draft, setDraft] = useState<(Pick<Transition, "before" | "after"> & { edge: Edge; x: number; y: number }) | null>(null);
  const drag = useRef<{ edge: Edge; x: number; pointer: number } | null>(null);
  const shown = draft ?? t;
  const frames = shown.before + shown.after;
  const width = frames * ppf;
  const when = formatCompact(cut.at, seq.fps);
  const from = seq.clips.find((c) => c.id === t.from)!;
  const to = seq.clips.find((c) => c.id === t.to)!;
  const blocked = api.getState().unsupported("updateTransition");

  /** Sides with one edge moved by `delta` frames (later is positive), kept inside both clips and at least a frame long. */
  const moved = (edge: Edge, delta: number) => {
    const next = edge === "before" ? { before: Math.min(from.duration, Math.max(0, t.before - delta)), after: t.after } : { before: t.before, after: Math.min(to.duration, Math.max(0, t.after + delta)) };
    return next.before + next.after === 0 ? (edge === "before" ? { ...next, before: 1 } : { ...next, after: 1 }) : next;
  };
  const commit = (sides: Pick<Transition, "before" | "after">, edge: Edge) => {
    if (sides.before === t.before && sides.after === t.after) return;
    const why = transitionProblem(seq, { ...t, ...sides });
    if (why) return api.getState().notify(why);
    const patch = edge === "before" ? { before: sides.before } : { after: sides.after };
    const n = sides.before + sides.after;
    void api.getState().edit({ type: "updateTransition", id: t.id, patch }, `Changed the dissolve at ${when} to ${framesText(n)}`, `Change dissolve at ${when}`);
  };

  const onDown = (edge: Edge) => (e: PointerEvent<HTMLSpanElement>) => {
    if (e.button !== 0 || locked || blocked) return;
    e.stopPropagation();
    e.preventDefault();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    drag.current = { edge, x: e.clientX, pointer: e.pointerId };
    api.getState().selectTransition(t.id);
  };
  const onMove = (e: PointerEvent<HTMLSpanElement>) => {
    const d = drag.current;
    if (!d || d.pointer !== e.pointerId) return;
    const sides = moved(d.edge, Math.round((e.clientX - d.x) / ppf));
    setDraft({ ...sides, edge: d.edge, x: e.clientX, y: e.clientY });
    api.getState().setTransitionPreview({ ...t, ...sides });
  };
  const onUp = (e: PointerEvent<HTMLSpanElement>) => {
    const d = drag.current;
    if (!d || d.pointer !== e.pointerId) return;
    drag.current = null;
    const sides = moved(d.edge, Math.round((e.clientX - d.x) / ppf));
    setDraft(null);
    api.getState().setTransitionPreview(null);
    commit(sides, d.edge);
  };
  // A cancelled pointer (the OS took it, the window lost it) saves nothing: the dissolve stays as it was.
  const onCancel = (e: PointerEvent<HTMLSpanElement>) => {
    if (drag.current?.pointer !== e.pointerId) return;
    drag.current = null;
    setDraft(null);
    api.getState().setTransitionPreview(null);
  };
  const onKey = (edge: Edge) => (e: KeyboardEvent<HTMLSpanElement>) => {
    const step = e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0;
    if (!step || locked || blocked) return;
    e.preventDefault();
    e.stopPropagation();
    commit(moved(edge, step), edge);
  };
  const handle = (edge: Edge) => (
    <span
      role="slider"
      tabIndex={locked || blocked ? -1 : 0}
      className={styles.edge}
      data-edge={edge}
      aria-label={edge === "before" ? `Start of the dissolve at ${when}` : `End of the dissolve at ${when}`}
      aria-valuetext={edge === "before" ? `${framesText(shown.before)} before the cut` : `${framesText(shown.after)} after the cut`}
      aria-valuenow={shown[edge]}
      aria-disabled={locked || !!blocked || undefined}
      onPointerDown={onDown(edge)}
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={onCancel}
      onKeyDown={onKey(edge)}
    />
  );

  const long = (n: number) => `${Number((n / seq.fps).toFixed(2))} s`;
  return (
    <div
      className={styles.bar}
      style={{ left: (cut.at - shown.before) * ppf, width: Math.max(width, 24) }}
      data-selected={selected || undefined}
      data-dragging={draft ? "" : undefined}
      title={blocked ?? `Dissolve, ${framesText(frames)}`}
    >
      {handle("before")}
      <button
        type="button"
        className={styles.label}
        aria-pressed={selected}
        aria-label={`Dissolve at ${when}, ${framesText(frames)}`}
        onClick={() => api.getState().selectTransition(t.id)}
      >
        {width >= 72 ? "Dissolve" : `${frames}f`}
      </button>
      {handle("after")}
      {draft && (
        <PointerReadout x={draft.x} y={draft.y} detail={`${long(frames)} long`}>
          {draft.edge === "before" ? `Starts ${long(draft.before)} before the cut` : `Ends ${long(draft.after)} after the cut`}
        </PointerReadout>
      )}
    </div>
  );
}
