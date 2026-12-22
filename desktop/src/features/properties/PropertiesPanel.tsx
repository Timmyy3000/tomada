import { useMemo, useState, type ReactNode } from "react";
import { OverlayScroll } from "../../components/OverlayScroll";
import type { Clip, Project } from "../../domain/types";
import { useEditor } from "../../state/store";
import { CaptionStyleSection } from "../captions/CaptionStyleSection";
import { isPictureClip } from "../effects/EffectsPanel";
import { AssetProperties } from "./AssetProperties";
import { ClipProperties } from "./ClipProperties";
import { LayerProperties } from "./LayerProperties";
import { MultiProperties } from "./MultiProperties";
import { OpenSection } from "./parts";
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
  const asset = selectedAssetId ? project.media.find((m) => m.id === selectedAssetId) : undefined;
  if (layerIds.length) return <Panel kind="layers"><LayerProperties project={project} ids={layerIds} /></Panel>;
  if (cue) return <Panel kind="caption"><Old><CaptionStyleSection key={cue.id} seq={project.sequence} cue={cue} /></Old></Panel>;
  if (transition) return <Panel kind="cut"><Old><TransitionProperties project={project} transition={transition} /></Old></Panel>;
  if (selectedCut) return <Panel kind="cut"><Old><CutProperties project={project} cut={selectedCut} /></Old></Panel>;
  if (clips.length && links.size === 1) {
    const clip = primaryOf(project, clips);
    return (
      <Panel kind={isPictureClip(project, clip) ? "picture" : "sound"}>
        <ClipProperties key={clip.id} project={project} clip={clip} />
      </Panel>
    );
  }
  if (clips.length) return <Panel kind="several"><Old><MultiProperties project={project} clips={clips} count={links.size} /></Old></Panel>;
  if (asset) return <Panel kind="media"><Old><AssetProperties project={project} asset={asset} /></Old></Panel>;
  return <Panel kind="nothing"><Old><p className={styles.empty}>Select a clip to see its properties.</p></Old></Panel>;
}
const Old = ({ children }: { children: ReactNode }) => <div className={styles.old}>{children}</div>;

/** What is open at first, for a kind that has little else to show. */
const FIRST: Record<string, string> = { sound: "time", layers: "inside" };

/** The panel, with the section left open for this kind of selection. */
function Panel({ kind, children }: { kind: string; children: ReactNode }) {
  const [left, setLeft] = useState<Record<string, string | null>>({});
  const open = kind in left ? left[kind]! : (FIRST[kind] ?? null);
  const value = useMemo(() => ({ open, setOpen: (id: string | null) => setLeft((l) => ({ ...l, [kind]: id })) }), [open, kind]);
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
