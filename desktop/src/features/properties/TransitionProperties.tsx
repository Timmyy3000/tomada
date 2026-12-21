import { ArrowRight, Trash2 } from "lucide-react";
import { IconButton } from "../../components/Button";
import { clipName } from "../../domain/clips";
import { formatCompact } from "../../domain/time";
import { cutOf } from "../../domain/transitions";
import type { Clip, Project, Transition } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { usePoster } from "../media/posters";
import { formatSeconds } from "../timeline/editMath";
import styles from "./PropertiesPanel.module.css";

/** The clip pair and cut a transition or a picked cut sits on: thumbnails, "V1 · 0:08", "street.mov → interview-b.mp4". */
function CutHeader({ project, from, to, at }: { project: Project; from: Clip; to: Clip; at: number }) {
  const track = project.sequence.tracks.find((t) => t.id === from.trackId);
  return (
    <header className={`${styles.header} ${styles.cutHeader}`}>
      <div className={styles.pair}>
        <PairThumb project={project} clip={from} />
        <ArrowRight size={14} aria-hidden />
        <PairThumb project={project} clip={to} />
        <span className={styles.meta}>
          {track?.ref ?? "?"} · {formatCompact(at, project.sequence.fps)}
        </span>
      </div>
      <h2 className={`${styles.name} selectable`}>
        {clipName(project.media, from, "clip")} → {clipName(project.media, to, "clip")}
      </h2>
    </header>
  );
}

export function PairThumb({ project, clip }: { project: Project; clip: Clip }) {
  const poster = usePoster(project.media.find((m) => m.id === clip.assetId));
  return <span className={styles.pairThumb}>{poster.state === "ready" && <img src={poster.url} alt="" />}</span>;
}

/** 17D: a selected dissolve. Its edges are dragged on the timeline; here it reads back and can be deleted. */
export function TransitionProperties({ project, transition: t }: { project: Project; transition: Transition }) {
  const api = useEditorApi();
  const { fps } = project.sequence;
  const cut = cutOf(project.sequence, t.from, t.to);
  const from = project.sequence.clips.find((c) => c.id === t.from);
  const to = project.sequence.clips.find((c) => c.id === t.to);
  if (!cut || !from || !to) return null;
  const at = formatCompact(cut.at, fps);
  const frames = t.before + t.after;
  const locked = [from, to].some((c) => project.sequence.tracks.find((tr) => tr.id === c.trackId)?.locked);
  const blocked = api.getState().unsupported("removeTransition") ?? (locked ? "The cut is on a locked track." : null);
  const hold = t.before === t.after ? `Holds ${t.before} frames at each edge.` : `${t.before} frames before the cut and ${t.after} after.`;
  return (
    <>
      <CutHeader project={project} from={from} to={to} at={cut.at} />
      <section className={styles.section} aria-labelledby="props-transition">
        <div className={styles.sectionHead}>
          <h3 id="props-transition" className={styles.effectName}>
            Dissolve
          </h3>
          <IconButton
            label={`Delete the dissolve at ${at}`}
            title={blocked ?? undefined}
            disabled={!!blocked}
            onClick={() => void api.getState().edit({ type: "removeTransition", id: t.id }, `Deleted the dissolve at ${at}`, `Delete dissolve at ${at}`)}
          >
            <Trash2 size={16} />
          </IconButton>
        </div>
        <div className={styles.effectRow}>
          <span>Duration</span>
          <span className={styles.unitField} data-testid="transition-seconds">
            {formatSeconds(frames, fps)}
          </span>
          <span data-testid="transition-frames">{frames === 1 ? "1 frame" : `${frames} frames`}</span>
        </div>
        <p className={styles.hint}>{hold} Clip timing and audio stay unchanged.</p>
        {blocked && <p className={styles.hint}>{blocked}</p>}
      </section>
    </>
  );
}

/** A cut picked with its + before a transition is applied (17C). */
export function CutProperties({ project, cut }: { project: Project; cut: { from: string; to: string } }) {
  const c = cutOf(project.sequence, cut.from, cut.to);
  const from = project.sequence.clips.find((x) => x.id === cut.from);
  const to = project.sequence.clips.find((x) => x.id === cut.to);
  if (!c || !from || !to) return null;
  return (
    <>
      <CutHeader project={project} from={from} to={to} at={c.at} />
      <p className={styles.hint}>A hard cut. Pick a transition for it in Effects.</p>
    </>
  );
}
