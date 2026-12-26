import { useEffect, useRef, type ReactNode } from "react";
import { Film, Music, Shapes, Type, type LucideIcon } from "lucide-react";
import { isVisible } from "../../app/layout/model";
import { useLayout } from "../../app/layout/store";
import { Button } from "../../components/Button";
import { clipName } from "../../domain/clips";
import { whatIs } from "../../domain/layers";
import type { Clip, MediaAsset, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { Blank } from "../media/library";
import { usePoster } from "../media/posters";
import { isAudioTrack } from "../timeline/trackStyle";
import styles from "./EffectsPanel.module.css";

/**
 * Whether a clip has a picture to filter. Its track decides, not its asset: a video with sound places a
 * sound clip of the same asset on a sound track (L17 review P1).
 */
export function isPictureClip(project: Project, c: Clip): boolean {
  const track = project.sequence.tracks.find((t) => t.id === c.trackId);
  return !c.text && !!track && !isAudioTrack(track);
}

/** The picture clip effects apply to: the top selected clip with media (text and sound clips have no picture to filter). */
export function filterTarget(project: Project, selected: string[]): Clip | undefined {
  const order = new Map(project.sequence.tracks.map((t, i) => [t.id, i]));
  return project.sequence.clips
    .filter((c) => selected.includes(c.id) && isPictureClip(project, c))
    .sort((a, b) => (order.get(a.trackId) ?? 0) - (order.get(b.trackId) ?? 0))[0];
}

/** The clip a panel works on, what it is called and the file its tile shows: its own, or that of the clip under the playhead. */
export function useTarget(project: Project) {
  const selected = useEditor((s) => s.selectedClipIds);
  const clip = filterTarget(project, selected);
  // An id, so nothing is drawn again until another clip comes under the playhead.
  const under = useEditor((s) => (clip ? null : (project.sequence.clips.find((c) => c.start <= s.frame && s.frame < c.start + c.duration && isPictureClip(project, c))?.id ?? null)));
  const shown = clip ?? project.sequence.clips.find((c) => c.id === under);
  return { clip, name: clip ? clipName(project.media, clip, "clip") : "", asset: project.media.find((m) => m.id === shown?.assetId) };
}

/** One preview at a time: a pick drops the others, so the viewer never draws two kinds with one tag. */
export function useDropPreviews() {
  const api = useEditorApi();
  return () => {
    const s = api.getState();
    if (s.effectPreview) s.setEffectPreview(null);
    if (s.transitionPreview) s.setTransitionPreview(null);
    if (s.motionPreview) s.setMotionPreview(null);
  };
}

/**
 * A tool's panel. A preview is there only while its Apply and Cancel are: leaving the tool, or closing or covering the
 * column, drops it, unsaved. So does Escape.
 */
export function Tool({ previewing, children, foot }: { previewing: boolean; children: ReactNode; foot?: ReactNode }) {
  const drop = useDropPreviews();
  const latest = useRef(drop);
  latest.current = drop;
  const shown = useLayout((s) => isVisible(s.layout, "media"));
  useEffect(() => {
    if (!shown) latest.current();
  }, [shown]);
  useEffect(() => () => latest.current(), []);
  return (
    <div
      className={styles.tool}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || !previewing) return;
        e.stopPropagation();
        drop();
      }}
    >
      <div className={styles.body}>{children}</div>
      {foot}
    </div>
  );
}

/** The clip the tiles are for. */
export const OnClip = ({ name, icon: Icon = Film }: { name: string; icon?: LucideIcon }) => (
  <p className={styles.onClip}>
    <Icon size={14} aria-hidden />
    <span>{name}</span>
  </p>
);

/** One effect: its picture and its name. `on` is the ring of what is on, or being tried. */
export function Tile({ name, trying, on, blocked, onClick, children }: { name: string; trying: boolean; on: boolean; /** Why it can't be tried now. */ blocked?: string | undefined; onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" className={styles.tile} aria-pressed={trying} data-on={on || trying || undefined} aria-disabled={blocked ? true : undefined} title={blocked ?? `Preview ${name}`} onClick={() => !blocked && onClick()}>
      <span className={styles.thumb}>{children}</span>
      <span className={styles.tileName}>{name}</span>
    </button>
  );
}

export function Poster({ asset, className }: { asset: MediaAsset | undefined; className?: string | undefined }) {
  const poster = usePoster(asset);
  return poster.state === "ready" ? <img src={poster.url} alt="" className={className} /> : null;
}

/** What is picked, when it is something without a picture of its own: what it is, and where its look is. Null otherwise. */
export function NotAPicture({ project, tool }: { project: Project; tool: string }) {
  const api = useEditorApi();
  const clipId = useEditor((s) => s.selectedClipIds[0]);
  const layerId = useEditor((s) => s.selectedLayerIds[0]);
  const clip = project.sequence.clips.find((c) => c.id === clipId);
  const layer = project.sequence.layers?.find((l) => l.id === layerId);
  if (!clip && !layer) return null;
  const text = clip ? !!clip.text : layer!.kind === "text";
  const name = clip ? clipName(project.media, clip) : text ? layer!.words || "Text" : whatIs(layer!);
  return (
    <>
      <OnClip name={name} icon={text ? Type : clip ? Music : Shapes} />
      <Blank title={`${tool} on video clips`} actions={<Button onClick={() => api.getState().setDockTab("properties")}>Open Properties</Button>}>
        <p>{text ? `${name} is text. Its look is in Properties.` : clip ? `${name} is sound here. Its settings are in Properties.` : name === "Graphic" ? "This is a graphic. Its look is in Properties." : "This is not a video clip. Its look is in Properties."}</p>
      </Blank>
    </>
  );
}

/** The foot's buttons while something is being tried. `to` says what it goes on, for those who hear the button alone. */
export function ApplyOrCancel({ to, blocked, onApply, onCancel }: { to: string; blocked: string | null; onApply: () => void; onCancel: () => void }) {
  return (
    <>
      <Button variant="primary" aria-label={`Apply to ${to}`} disabled={!!blocked} title={blocked ?? undefined} onClick={onApply}>
        Apply
      </Button>
      <Button variant="quiet" onClick={onCancel}>
        Cancel
      </Button>
    </>
  );
}
