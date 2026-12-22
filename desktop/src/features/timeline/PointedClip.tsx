import { useEffect, useState } from "react";
import { PointerReadout } from "../../components/PointerReadout";
import { clipName } from "../../domain/clips";
import type { Frames } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { splitPlan } from "./editMath";
import { clock, spanOf } from "./names";
import { isAudioTrack } from "./trackStyle";
import styles from "./Timeline.module.css";

/**
 * With the razor, or while something is picked for the Agent, a press on a clip acts at once: this says beside the
 * pointer what it would do, and the razor shows where it would cut. Mounted only then, and only it follows the pointer.
 */
export function PointedClip({ mode, frameAt }: { mode: "razor" | "pick"; frameAt: (clientX: number) => Frames }) {
  const api = useEditorApi();
  const [at, setAt] = useState<{ x: number; y: number; id: string; top: number; height: number } | null>(null);
  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      const el = e.target instanceof Element ? e.target.closest<HTMLElement>("[data-clip-id]") : null;
      const r = el?.getBoundingClientRect();
      setAt(el && r && !e.buttons ? { x: e.clientX, y: e.clientY, id: el.dataset.clipId!, top: r.top, height: r.height } : null);
    };
    const off = () => setAt(null);
    window.addEventListener("pointermove", onMove);
    document.documentElement.addEventListener("pointerleave", off);
    return () => {
      window.removeEventListener("pointermove", onMove);
      document.documentElement.removeEventListener("pointerleave", off);
    };
  }, []);
  const p = api.getState().project;
  const clip = at && p?.sequence.clips.find((c) => c.id === at.id);
  if (!at || !p || !clip) return null;
  const { fps } = p.sequence;
  if (mode === "pick") {
    return (
      <PointerReadout x={at.x} y={at.y} detail={spanOf(clip.start, clip.start + clip.duration, fps).detail}>
        {clipName(p.media, clip)}
      </PointerReadout>
    );
  }
  const frame = frameAt(at.x);
  const plan = splitPlan(p.sequence, [clip.id], frame);
  const sound = isAudioTrack(p.sequence.tracks.find((t) => t.id === clip.trackId)!);
  return (
    <>
      {plan.ids.length > 0 && <span className={styles.cutLine} style={{ left: at.x, top: at.top - 6, height: at.height + 12 }} aria-hidden />}
      <PointerReadout x={at.x} y={at.y} warn={!plan.ids.length} detail={plan.ids.length > 1 ? (sound ? "with its picture" : "with its sound") : undefined}>
        {plan.ids.length ? `Split at ${clock(frame, fps)}` : (plan.reason ?? "Nothing to split there.")}
      </PointerReadout>
    </>
  );
}
