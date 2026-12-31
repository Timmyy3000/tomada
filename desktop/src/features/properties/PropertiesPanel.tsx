import { useEffect, useMemo, useState, type ReactNode } from "react";
import { OverlayScroll } from "../../components/OverlayScroll";
import type { Clip, Project } from "../../domain/types";
import { useEditor } from "../../state/store";
import { CaptionStyleSection } from "../captions/CaptionStyleSection";
import { isPictureClip } from "../effects/parts";
import { AssetProperties } from "./AssetProperties";
import { partNamed } from "../../domain/parts";
import { scenesIn } from "../../domain/scenes";
import { SceneProperties } from "../scenes/SceneProperties";
import { ClipProperties } from "./ClipProperties";
import { PartProperties } from "./PartProperties";
import { CutProperties } from "./CutProperties";
import { LayerProperties } from "./LayerProperties";
import { MultiProperties } from "./MultiProperties";
import { NothingSelected } from "./NothingSelected";
import { OpenSection, useAskedSection } from "./parts";
import styles from "./PropertiesPanel.module.css";

export function PropertiesPanel() {
  const project = useEditor((s) => s.project);
  const selectedClipIds = useEditor((s) => s.selectedClipIds);
  const selectedAssetId = useEditor((s) => s.selectedAssetId);
  const selectedCut = useEditor((s) => s.selectedCut);
  const transitionId = useEditor((s) => s.selectedTransitionId);
  const cueId = useEditor((s) => s.selectedCueId);
  const layerIds = useEditor((s) => s.selectedLayerIds);
  const selectedPart = useEditor((s) => s.selectedPart);
  if (!project) return null;
  const part = partNamed(project.sequence, selectedPart);
  if (part) return <Panel kind="part"><PartProperties project={project} part={part} /></Panel>;
  const transition = transitionId ? project.sequence.transitions?.find((t) => t.id === transitionId) : undefined;

  const clips = selectedClipIds.map((id) => project.sequence.clips.find((c) => c.id === id)).filter((c): c is Clip => c !== undefined);
  // A picture clip and its linked sound selected together read as one clip.
  const links = new Set(clips.map((c) => c.linkId ?? c.id));
  const cue = cueId ? project.sequence.captions?.cues.find((c) => c.id === cueId) : undefined;
  const asset = selectedAssetId ? project.media.find((m) => m.id === selectedAssetId) : undefined;
  if (layerIds.length) return <Panel kind="layers"><LayerProperties project={project} ids={layerIds} /></Panel>;
  if (cue) return <Panel kind="caption"><CaptionStyleSection key={cue.id} seq={project.sequence} cue={cue} /></Panel>;
  if (transition) return <Panel kind="cut"><CutProperties project={project} cut={transition} transition={transition} /></Panel>;
  if (selectedCut) return <Panel kind="cut"><CutProperties project={project} cut={selectedCut} /></Panel>;
  if (clips.length && links.size === 1) {
    const clip = primaryOf(project, clips);
    const scene = clip.scene && isPictureClip(project, clip) && scenesIn(project.sequence).find((s) => s.clip.id === clip.id);
    if (scene) return <Panel kind="scene"><SceneProperties key={clip.id} project={project} of={scene} /></Panel>;
    return (
      <Panel kind={isPictureClip(project, clip) ? "picture" : "sound"}>
        <ClipProperties key={clip.id} project={project} clip={clip} />
      </Panel>
    );
  }
  if (clips.length) return <Panel kind="several"><MultiProperties project={project} clips={clips} count={links.size} /></Panel>;
  if (asset) return <Panel kind="media"><AssetProperties project={project} asset={asset} /></Panel>;
  return <Panel kind="nothing"><NothingSelected project={project} /></Panel>;
}

/** What is open at first, for a kind that has little else to show. */
const FIRST: Record<string, string> = { part: "inside", layers: "inside", caption: "style", several: "selected", media: "uses" };

/** The panel, with the section left open for this kind of selection. */
function Panel({ kind, children }: { kind: string; children: ReactNode }) {
  const [left, setLeft] = useState<Record<string, string | null>>({});
  const open = kind in left ? left[kind]! : (FIRST[kind] ?? null);
  const value = useMemo(() => ({ open, setOpen: (id: string | null) => setLeft((l) => ({ ...l, [kind]: id })) }), [open, kind]);
  const asked = useAskedSection((s) => s.id);
  useEffect(() => {
    if (asked === null) return;
    value.setOpen(asked);
    useAskedSection.setState({ id: null });
  }, [asked, value]);
  return (
    <OpenSection value={value}>
      <OverlayScroll className={styles.panel} wrapperClassName={styles.panelWrap}>
        {children}
      </OverlayScroll>
    </OpenSection>
  );
}

function primaryOf(project: Project, clips: Clip[]): Clip {
  const order = new Map(project.sequence.tracks.map((t, i) => [t.id, i]));
  return [...clips].sort((a, b) => (order.get(a.trackId) ?? 0) - (order.get(b.trackId) ?? 0))[0]!;
}
