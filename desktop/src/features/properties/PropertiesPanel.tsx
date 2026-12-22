import type { ReactNode } from "react";
import { OverlayScroll } from "../../components/OverlayScroll";
import type { Clip, Project } from "../../domain/types";
import { useEditor } from "../../state/store";
import { CaptionStyleSection } from "../captions/CaptionStyleSection";
import { AssetProperties } from "./AssetProperties";
import { ClipProperties } from "./ClipProperties";
import { LayerProperties } from "./LayerProperties";
import { MultiProperties } from "./MultiProperties";
import styles from "./PropertiesPanel.module.css";
import { CutProperties, TransitionProperties } from "./TransitionProperties";

export function PropertiesPanel() {
  const project = useEditor((s) => s.project);
  const selectedClipIds = useEditor((s) => s.selectedClipIds);
  const selectedAssetId = useEditor((s) => s.selectedAssetId);
  const selectedCut = useEditor((s) => s.selectedCut);
  const transitionId = useEditor((s) => s.selectedTransitionId);
  const cueId = useEditor((s) => s.selectedCueId);
  const layerIds = useEditor((s) => s.selectedLayerIds);
  if (!project) return null;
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
  else if (clips.length > 0 && links.size === 1) body = <ClipProperties key={primaryOf(project, clips).id} project={project} clip={primaryOf(project, clips)} />;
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
