import { useEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { Pause, Play, SkipBack, SkipForward, Volume2, VolumeX } from "lucide-react";
import { IconButton } from "../../components/Button";
import { clock, cutsOf, listed, type Shape, type ShapeKind } from "../../domain/review";
import { formatCompact } from "../../domain/time";
import type { Frames, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { COLORS, pathOf, thick } from "./pictures";
import { begin, draw, enterReview, follow, placesOf, select, stretch, useReview } from "./store";
import styles from "./Review.module.css";

/** How long a note's drawing is shown while the film passes it. */
const PASSES_S = 1.5;
/** A press that goes no further than this (px) draws nothing. */
const CLICK = 4;

function Drawing({ shapes, width, height, faint }: { shapes: readonly Shape[]; width: number; height: number; faint?: boolean }) {
  const w = thick(width, height);
  return (
    <g className={styles.lines} data-faint={faint || undefined}>
      {shapes.map((s, i) => {
        const d = pathOf(s, width, height);
        return (
          <g key={i}>
            <path d={d} strokeWidth={w * 1.7} className={styles.edge} />
            <path d={d} strokeWidth={w} stroke={COLORS[s.color]} />
          </g>
        );
      })}
    </g>
  );
}

/** Over the film's picture in Review: where it is drawn on, and what was drawn. */
export function ReviewCanvas({ project }: { project: Project }) {
  const api = useEditorApi();
  const file = useReview((s) => s.file);
  const draft = useReview((s) => s.draft);
  const selected = useReview((s) => s.selected);
  const past = useReview((s) => s.past);
  const ready = useReview((s) => s.status === "ready");
  const root = useRef<SVGSVGElement>(null);
  const [live, setLive] = useState<Shape | null>(null);
  const { width, height } = project.sequence.frame;
  const fps = project.sequence.fps;
  const places = file && placesOf(file, project);
  const note = file?.notes.find((n) => n.id === selected);
  const place = selected ? places?.get(selected) : undefined;
  // Only what changes what is drawn is heard of the playhead: playing, this draws nothing anew from frame to frame.
  const at = useEditor((s) => !s.playing && place !== undefined && s.frame === place.frame);
  const spans = useMemo(
    () =>
      (file ? listed(file) : []).flatMap((n) => {
        const p = places?.get(n.id);
        if (!p || !n.shapes.length || n.state !== "open" || p.state === "gone" || p.state === "unclear" || p.state === "replaced") return [];
        if (p.end !== null) return [{ id: n.id, from: p.frame, to: p.end }];
        // Only over its own shot: near the end of one it comes sooner.
        const shot = project.sequence.clips.find((c) => c.id === p.clip);
        const ends = Math.min(p.frame + PASSES_S * fps, shot ? shot.start + shot.duration : Infinity);
        return [{ id: n.id, from: Math.max(shot?.start ?? 0, Math.min(p.frame, ends - PASSES_S * fps)), to: ends }];
      }),
    [file, places, fps, project.sequence.clips],
  );
  const passing = useEditor((s) => (s.playing ? spans.filter((x) => s.frame >= x.from && s.frame < x.to).map((x) => x.id).join() : ""));

  const press = (e: PointerEvent<SVGSVGElement>) => {
    if (e.button !== 0 || !ready) return;
    e.preventDefault();
    const el = root.current!;
    const box = el.getBoundingClientRect();
    const s = api.getState();
    const { tool, color, draft: writing, keepPlaying } = useReview.getState();
    // The picture that was pressed on is the one that is meant, and it stands still under the hand.
    const [frame, playing] = [s.frame, s.playing];
    if (!keepPlaying) s.setPlaying(false);
    const kind: ShapeKind = e.shiftKey ? "arrow" : e.ctrlKey || e.metaKey ? "box" : tool;
    const to = (ev: { clientX: number; clientY: number }): [number, number] => [Math.min(1, Math.max(0, (ev.clientX - box.left) / box.width)), Math.min(1, Math.max(0, (ev.clientY - box.top) / box.height))];
    const points = [to(e)];
    let far = false;
    const shape = (): Shape => ({ kind, color, points: kind === "pen" ? [...points] : [points[0]!, points.at(-1)!] });
    const move = (ev: globalThis.PointerEvent) => {
      far ||= Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) >= CLICK;
      for (const c of kind === "pen" && ev.getCoalescedEvents?.().length ? ev.getCoalescedEvents() : [ev]) points.push(to(c));
      if (far) setLive(shape());
    };
    const end = (ev: globalThis.PointerEvent) => {
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", end);
      el.removeEventListener("pointercancel", end);
      setLive(null);
      if (far && ev.type === "pointerup") {
        if (!writing) begin(api, frame, playing);
        draw(shape());
        document.getElementById(FIELD_ID)?.focus();
      } else if (playing) api.getState().setPlaying(true);
    };
    el.setPointerCapture?.(e.pointerId);
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", end);
    el.addEventListener("pointercancel", end);
  };

  const lost = place?.state === "gone" || place?.state === "unclear";
  const still = note?.still_drawn ?? note?.still;
  const picture = still ? api.getState().client.reviewPictureUrl?.(project.id, still) : undefined;
  // The shot as it is now, large, and what the note was about beside it: the lines would be at the wrong place.
  const compare = !draft && at && !!note && !lost && (past || place?.state === "replaced");
  return (
    <>
      {!draft && at && lost && picture && <img className={styles.was} src={picture} alt="" />}
      <svg ref={root} className={styles.canvas} viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" onPointerDown={press} data-review-canvas aria-hidden>
        {draft && <Drawing shapes={draft.shapes} width={width} height={height} />}
        {!draft && at && note && !lost && !compare && <Drawing shapes={note.shapes} width={width} height={height} faint={note.state !== "open"} />}
        {!draft && passing && file?.notes.filter((n) => passing.split(",").includes(n.id)).map((n) => <Drawing key={n.id} shapes={n.shapes} width={width} height={height} />)}
        {live && <Drawing shapes={[live]} width={width} height={height} />}
      </svg>
      {!draft && at && lost && <span className={styles.tag}>{place.state === "gone" ? "From your note. Not in the film now" : "From your note. It isn’t clear which shot this is now"}</span>}
      {compare && picture && (
        <span className={styles.inset}>
          <img src={picture} alt="" style={{ aspectRatio: `${width} / ${height}` }} />
          <i>Your note</i>
        </span>
      )}
    </>
  );
}

/** The field a note is typed in. */
export const FIELD_ID = "review-note";

/** Play, the time and the whole film on one line, with its shots and the notes. */
export function ReviewStrip({ project, total, playing, muted, onForward, onMute }: { project: Project; total: Frames; playing: boolean; muted: boolean; onForward: () => void; onMute: () => void }) {
  const api = useEditorApi();
  const fps = project.sequence.fps;
  const file = useReview((s) => s.file);
  const selected = useReview((s) => s.selected);
  const draft = useReview((s) => s.draft);
  const ruler = useRef<HTMLSpanElement>(null);
  const [end, setEnd] = useState<{ id: string; at: Frames } | null>(null);
  const places = file && placesOf(file, project);
  const notes = file ? listed(file) : [];
  const cuts = useMemo(() => cutsOf(project.sequence, total), [project.sequence, total]);
  const pct = (f: Frames) => `${total ? (Math.min(f, total) / total) * 100 : 0}%`;
  const frameAt = (x: number) => {
    const r = ruler.current!.getBoundingClientRect();
    return Math.round(Math.min(1, Math.max(0, (x - r.left) / r.width)) * total);
  };
  const drag = (e: PointerEvent<HTMLElement>, move: (f: Frames, far: boolean) => void, done?: (f: Frames, far: boolean) => void) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const el = e.currentTarget;
    let far = false;
    const go = (ev: globalThis.PointerEvent) => move(frameAt(ev.clientX), (far ||= Math.abs(ev.clientX - e.clientX) >= CLICK));
    const up = (ev: globalThis.PointerEvent) => {
      el.removeEventListener("pointermove", go);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      done?.(frameAt(ev.clientX), far && ev.type === "pointerup");
    };
    el.setPointerCapture?.(e.pointerId);
    el.addEventListener("pointermove", go);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  };
  return (
    <div className={styles.strip}>
      <span className={styles.transport}>
        <IconButton label="Previous frame" title="Previous frame  ←" onClick={() => api.getState().step(-1)}>
          <SkipBack size={17} />
        </IconButton>
        <IconButton
          label={playing ? "Pause" : "Play"}
          title={playing ? "Pause  Space" : "Play  Space"}
          className={styles.play}
          disabled={total <= 0}
          onClick={() => {
            onForward();
            api.getState().togglePlay();
          }}
        >
          {playing ? <Pause size={20} /> : <Play size={20} />}
        </IconButton>
        <IconButton label="Next frame" title="Next frame  →" onClick={() => api.getState().step(1)}>
          <SkipForward size={17} />
        </IconButton>
      </span>
      <Time fps={fps} total={total} />
      <span
        ref={ruler}
        className={styles.ruler}
        data-review-ruler
        onPointerDown={(e) => {
          api.getState().seek(frameAt(e.clientX));
          drag(e, (f) => api.getState().seek(f));
        }}
      >
        {cuts.slice(0, -1).map((c, i) => (
          <span key={c} className={styles.shot} style={{ left: `calc(${pct(c)} + ${i ? 1 : 0}px)`, right: `calc(100% - ${pct(cuts[i + 1]!)} + 1px)` }} />
        ))}
        <Head total={total} />
        {notes.map((n) => {
          const p = places?.get(n.id);
          if (!p || p.state === "gone" || p.state === "unclear") return null;
          const to = end?.id === n.id ? (end.at > p.frame ? end.at : null) : p.end;
          const on = selected === n.id || draft?.id === n.id || undefined;
          const done = n.state !== "open" || undefined;
          return (
            <span key={n.id}>
              {to !== null && <span className={styles.band} data-on={on} data-done={done} style={{ left: pct(p.frame), width: `calc(${pct(to)} - ${pct(p.frame)})` }} />}
              <button
                type="button"
                tabIndex={-1}
                className={styles.mark}
                data-on={on}
                data-done={done}
                style={{ left: pct(p.frame) }}
                aria-label={`Note at ${clock(p.frame, fps)}`}
                title={`${clock(p.frame, fps)}${n.text ? `  ${n.text.slice(0, 80)}` : ""}\nDrag to the right for a stretch of the film`}
                onPointerDown={(e) =>
                  drag(
                    e,
                    (f, far) => far && setEnd({ id: n.id, at: f }),
                    (f, far) => {
                      setEnd(null);
                      if (far) stretch(api, n.id, f);
                      else select(api, n.id);
                    },
                  )
                }
              />
            </span>
          );
        })}
        {draft?.for === "new" && <span className={styles.mark} data-on style={{ left: pct(draft.frame) }} />}
      </span>
      <IconButton label="Mute preview" aria-pressed={muted} onClick={onMute}>
        {muted ? <VolumeX size={17} /> : <Volume2 size={17} />}
      </IconButton>
    </div>
  );
}

// Only these two hear of every frame.
function Time({ fps, total }: { fps: number; total: Frames }) {
  const frame = useEditor((s) => s.frame);
  return (
    <span className={styles.time}>
      {clock(frame, fps)}
      <i>/ {formatCompact(total, fps)}</i>
    </span>
  );
}
function Head({ total }: { total: Frames }) {
  const at = useEditor((s) => (total ? Math.min(1, s.frame / total) * 100 : 0));
  return (
    <>
      <span className={styles.played} style={{ transform: `scaleX(${at / 100})` }} />
      <span className={styles.head} style={{ left: `${at}%` }} />
    </>
  );
}

/** Small marks of the open notes on the timeline's ruler; a press shows the note in Review. */
export function ReviewMarks({ project, left, x }: { project: Project; left: number; x: (f: Frames) => number }) {
  const api = useEditorApi();
  const file = useReview((s) => s.file);
  const open = useMemo(() => (file && !project.id.includes("?scene=") ? listed(file) : []), [file, project.id]);
  if (!open.length || !file) return null;
  const places = placesOf(file, project);
  return open.map((n) => {
    const p = places.get(n.id);
    return !p || p.state === "gone" || p.state === "unclear" ? null : (
      <button
        key={n.id}
        type="button"
        tabIndex={-1}
        className={styles.onRuler}
        data-done={n.state !== "open" || undefined}
        style={{ left: left + x(p.frame) }}
        aria-label={`Review note at ${clock(p.frame, project.sequence.fps)}`}
        title={`${n.text.slice(0, 120) || "A drawing"}\nClick to show it in Review`}
        onPointerDown={(e) => e.stopPropagation()}
        onClick={() => void enterReview(api).then(() => select(api, n.id))}
      />
    );
  });
}

/** Keeps the notes of the open film at hand, for as long as it is open. */
export function useNotes(projectId: string | undefined): void {
  const api = useEditorApi();
  const film = projectId?.replace(/\?.*$/s, "");
  useEffect(() => {
    if (!film || !api.getState().client.reviewLook) return undefined;
    return follow(api, film);
  }, [api, film]);
}
