import type { ReactNode } from "react";
import { Minus, Plus, Trash2 } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { clipName } from "../../domain/clips";
import { clipEnd } from "../../domain/edits";
import { formatDuration, formatTimecode } from "../../domain/time";
import type { Clip, MediaAsset, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { LayerProperties } from "./LayerProperties";
import styles from "./PropertiesPanel.module.css";
import { OverlayScroll } from "../../components/OverlayScroll";
import { EffectsSection } from "./EffectsSection";
import { isPictureClip } from "../effects/EffectsPanel";
import { TransformSection } from "./TransformSection";
import { CaptionStyleSection } from "../captions/CaptionStyleSection";
import { CutProperties, PairThumb, TransitionProperties } from "./TransitionProperties";

export function PropertiesPanel() {
  const project = useEditor((s) => s.project);
  const selectedClipIds = useEditor((s) => s.selectedClipIds);
  const selectedAssetId = useEditor((s) => s.selectedAssetId);
  const selectedCut = useEditor((s) => s.selectedCut);
  const transitionId = useEditor((s) => s.selectedTransitionId);
  const cueId = useEditor((s) => s.selectedCueId);
  if (!project) return null;
  const layerIds = useEditor((s) => s.selectedLayerIds);
  const transition = transitionId ? project.sequence.transitions?.find((t) => t.id === transitionId) : undefined;

  const clips = selectedClipIds.map((id) => project.sequence.clips.find((c) => c.id === id)).filter((c): c is Clip => c !== undefined);
  // A picture clip and its linked sound selected together read as one clip.
  const links = new Set(clips.map((c) => c.linkId ?? c.id));
  const cue = cueId ? project.sequence.captions?.cues.find((c) => c.id === cueId) : undefined;
  let body: ReactNode;
  if (layerIds.length) body = <LayerProperties project={project} ids={layerIds} />;
  else if (cue) body = <CaptionStyleSection key={cue.id} seq={project.sequence} cue={cue} />;
  else if (transition) body = <TransitionProperties project={project} transition={transition} />;
  else if (selectedCut) body = <CutProperties project={project} cut={selectedCut} />;
  else if (clips.length > 0 && links.size === 1) body = <ClipProperties project={project} clip={primaryOf(project, clips)} />;
  else if (clips.length > 1) body = <MultiProperties project={project} clips={clips} count={links.size} />;
  else {
    const asset = selectedAssetId ? project.media.find((m) => m.id === selectedAssetId) : undefined;
    body = asset ? <AssetProperties project={project} asset={asset} /> : <p className={styles.empty}>Select a clip to see its properties.</p>;
  }
  return (
    <OverlayScroll className={styles.panel} wrapperClassName={styles.panelWrap}>
      {body}
    </OverlayScroll>
  );
}

function primaryOf(project: Project, clips: Clip[]): Clip {
  const order = new Map(project.sequence.tracks.map((t, i) => [t.id, i]));
  return [...clips].sort((a, b) => (order.get(a.trackId) ?? 0) - (order.get(b.trackId) ?? 0))[0]!;
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className={styles.row}>
      <dt>{label}</dt>
      <dd className="selectable">{children}</dd>
    </div>
  );
}

/** A time to a tenth of a second, as the header says it: 0:11.8. */
function tenths(f: number, fps: number): string {
  const s = Math.round((f / fps) * 10) / 10;
  const m = Math.floor(s / 60);
  return `${m}:${(s - m * 60).toFixed(1).padStart(4, "0")}`;
}

function ClipProperties({ project, clip }: { project: Project; clip: Clip }) {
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

function Stepper({ label, value, disabled, onStep }: { label: string; value: string; disabled: boolean; onStep: (delta: number) => void }) {
  return (
    <span className={styles.stepper}>
      <IconButton className={styles.step} label={`${label} −1 frame`} disabled={disabled} onClick={() => onStep(-1)}>
        <Minus size={14} />
      </IconButton>
      <span className={styles.tc}>{value}</span>
      <IconButton className={styles.step} label={`${label} +1 frame`} disabled={disabled} onClick={() => onStep(1)}>
        <Plus size={14} />
      </IconButton>
    </span>
  );
}

function AssetRows({ asset, fps }: { asset: MediaAsset; fps: number }) {
  return (
    <>
      <Row label="Length">{formatDuration(asset.duration, fps)}</Row>
      {asset.width && asset.height ? <Row label="Size">{`${asset.width} × ${asset.height}`}</Row> : null}
      <Row label="Sound">{asset.hasAudio ? "Yes" : "No sound"}</Row>
      {asset.status !== "ready" && <Row label="Status">{asset.statusDetail ?? asset.status}</Row>}
    </>
  );
}

function MultiProperties({ project, clips, count }: { project: Project; clips: Clip[]; count: number }) {
  const api = useEditorApi();
  const { fps } = project.sequence;
  const start = Math.min(...clips.map((c) => c.start));
  const end = Math.max(...clips.map(clipEnd));
  return (
    <>
      <header className={styles.header}>
        <h2 className={styles.name}>{count} clips selected</h2>
      </header>
      <section className={styles.section}>
        <dl className={styles.list}>
          <Row label="From">
            <span className={styles.tc}>{formatTimecode(start, fps)}</span>
          </Row>
          <Row label="To">
            <span className={styles.tc}>{formatTimecode(end, fps)}</span>
          </Row>
          <Row label="Total span">
            <span className={styles.tc}>{formatTimecode(end - start, fps)}</span>
          </Row>
        </dl>
      </section>
      <div className={styles.actions}>
        <Button compact onClick={() => void api.getState().edit({ type: "delete", clipIds: clips.map((c) => c.id) }, `Deleted ${count} clips`, `Delete ${count} clips`)}>
          <Trash2 size={16} aria-hidden />
          Delete clips
        </Button>
      </div>
    </>
  );
}

function AssetProperties({ project, asset }: { project: Project; asset: MediaAsset }) {
  const uses = new Set(project.sequence.clips.filter((c) => c.assetId === asset.id).map((c) => c.linkId ?? c.id)).size;
  return (
    <>
      <header className={styles.header}>
        <h2 className={`${styles.name} selectable`} title={asset.name}>
          {asset.name}
        </h2>
        <span className={styles.meta}>{asset.kind === "audio" ? "Audio" : asset.kind === "image" ? "Image" : "Video"} in the media list</span>
      </header>
      <section className={styles.section}>
        <dl className={styles.list}>
          <AssetRows asset={asset} fps={project.sequence.fps} />
        </dl>
        <p className={styles.hint}>{uses === 0 ? "Not on the timeline yet" : uses === 1 ? "Used once on the timeline" : `Used ${uses} times on the timeline`}</p>
      </section>
    </>
  );
}
