import { Trash2 } from "lucide-react";
import { Button } from "../../components/Button";
import { clipName } from "../../domain/clips";
import { clipEnd } from "../../domain/edits";
import { formatTimecode } from "../../domain/time";
import type { Clip, Project } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { isPictureClip } from "../effects/EffectsPanel";
import { AssetRows } from "./AssetProperties";
import { EffectsSection } from "./EffectsSection";
import { PairThumb, Row, Stepper } from "./parts";
import styles from "./PropertiesPanel.module.css";
import { TransformSection } from "./TransformSection";

/** A time to a tenth of a second, as the header says it: 0:11.8. */
function tenths(f: number, fps: number): string {
  const s = Math.round((f / fps) * 10) / 10;
  const m = Math.floor(s / 60);
  return `${m}:${(s - m * 60).toFixed(1).padStart(4, "0")}`;
}

export function ClipProperties({ project, clip }: { project: Project; clip: Clip }) {
  const api = useEditorApi();
  const { fps } = project.sequence;
  const asset = project.media.find((m) => m.id === clip.assetId);
  const track = project.sequence.tracks.find((t) => t.id === clip.trackId);
  const name = clipName(project.media, clip, "Clip");
  const tc = (f: number) => formatTimecode(f, fps);
  const group = clip.linkId ? project.sequence.clips.filter((c) => c.linkId === clip.linkId) : [clip];
  const ids = group.map((c) => c.id);
  // Linked clips trim together, so a lock on any of their tracks holds them all.
  const locked = group.some((c) => project.sequence.tracks.find((t) => t.id === c.trackId)?.locked);
  // Filters apply to pictures: not to sound or text clips (17B).
  const picture = isPictureClip(project, clip);

  const trim = (edge: "start" | "end", delta: number) => {
    const where = edge === "start" ? "start" : "end";
    const dir = (edge === "start") === delta < 0 ? "Extended" : "Shortened";
    // Picture and its linked sound are shown as one clip, so they trim together (one undo step).
    const ops = ids.map((id) => ({ type: "trim" as const, clipId: id, edge, delta }));
    void api.getState().edit(ops.length === 1 ? ops[0]! : { type: "batch", ops }, `${dir} ${name} by 1 frame at the ${where}`, `Trim ${name}`);
  };

  return (
    <>
      <header className={styles.header}>
        <div className={styles.clipHead}>
          {picture && <PairThumb project={project} clip={clip} />}
          <div>
            <h2 className={`${styles.name} selectable`} title={name}>
              {name}
            </h2>
            <span className={styles.meta}>
              {/* A picture says what it is and where it sits (60334): "Video · V2 · 0:11.8 – 0:17.8". */}
              {picture && `${asset?.kind === "image" ? "Image" : "Video"} · `}
              {track?.ref ?? "?"}
              {picture && ` · ${tenths(clip.start, fps)} – ${tenths(clipEnd(clip), fps)}`}
              {clip.linkId && " · linked to its sound"}
              {locked && " · locked"}
            </span>
          </div>
        </div>
      </header>

      {picture && <TransformSection project={project} clip={clip} name={name} locked={locked} />}

      <section className={styles.section} aria-labelledby="props-timeline">
        <h3 id="props-timeline" className={styles.sectionTitle}>
          Timeline
        </h3>
        <dl className={styles.list}>
          <Row label="Start">
            <Stepper label="Start" value={tc(clip.start)} disabled={locked} onStep={(d) => trim("start", d)} />
          </Row>
          <Row label="End">
            <Stepper label="End" value={tc(clipEnd(clip))} disabled={locked} onStep={(d) => trim("end", d)} />
          </Row>
          <Row label="Duration">
            <span className={styles.tc} data-testid="clip-duration">
              {tc(clip.duration)}
            </span>
          </Row>
        </dl>
        <p className={styles.hint}>Trim by a frame here or drag the clip edges on the timeline.</p>
      </section>

      <section className={styles.section} aria-labelledby="props-source">
        <h3 id="props-source" className={styles.sectionTitle}>
          Source
        </h3>
        <dl className={styles.list}>
          <Row label="In">
            <span className={styles.tc}>{tc(clip.sourceIn)}</span>
          </Row>
          <Row label="Out">
            <span className={styles.tc}>{tc(clip.sourceIn + clip.duration)}</span>
          </Row>
          {asset && <AssetRows asset={asset} fps={fps} />}
        </dl>
      </section>

      {picture && <EffectsSection clip={clip} name={name} locked={locked} />}

      <div className={styles.actions}>
        <Button
          compact
          disabled={locked}
          onClick={() => void api.getState().edit({ type: "delete", clipIds: ids }, ids.length > 1 ? `Deleted ${name} and its sound` : `Deleted ${name}`, `Delete ${name}`)}
        >
          <Trash2 size={16} aria-hidden />
          Delete clip
        </Button>
      </div>
    </>
  );
}
