import { useEffect, useState } from "react";
import { Button } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { replacedBy, zoomIn, zoomInEdit } from "../../domain/motion";
import { useEditor, useEditorApi } from "../../state/store";
import { Foot } from "../media/library";
import { formatSeconds } from "../timeline/editMath";
import styles from "./EffectsPanel.module.css";
import { ApplyOrCancel, filterTarget, NotAPicture, OnClip, Poster, Tile, Tool, useDropPreviews, useTarget } from "./parts";

/** Motion (17E): Zoom in on the selected clip, previewed in the viewer; Apply asks first when it would replace Scale keys. */
export function MotionTool() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project)!;
  const { fps } = project.sequence;
  const preview = useEditor((s) => s.motionPreview);
  const { clip, name, asset } = useTarget(project);
  const drop = useDropPreviews();
  const [confirming, setConfirming] = useState(false);
  const stale = !!preview && preview.clipId !== clip?.id;
  useEffect(() => {
    if (stale) api.getState().setMotionPreview(null);
  }, [stale, api]);
  const selection = useEditor((s) => s.selectedClipIds.length + s.selectedLayerIds.length > 0 && !filterTarget(project, s.selectedClipIds));
  if (selection)
    return (
      <Tool previewing={false}>
        <NotAPicture project={project} tool="Motion works" />
      </Tool>
    );

  const picked = clip && preview?.clipId === clip.id ? preview : null;
  const keys = clip ? zoomIn(clip, fps) : null;
  const tooShort = clip && !keys ? `${name} is too short for Zoom in.` : null;
  const pick = () => {
    if (!clip || !keys) return;
    drop();
    api.getState().setMotionPreview({ clipId: clip.id, label: "Zoom in", keys });
    // The viewer shows where it starts.
    api.getState().seek(clip.start + keys[0]!.at);
  };
  const foot = () => {
    if (!clip || !picked) return null;
    const locked = project.sequence.tracks.find((t) => t.id === clip.trackId)?.locked;
    const blocked = api.getState().unsupported("keyframe") ?? (locked ? `${name} is on a locked track.` : null);
    const replacing = replacedBy(clip);
    const commit = async () => {
      setConfirming(false);
      drop();
      if (await api.getState().edit(zoomInEdit(clip, picked.keys), `Applied Zoom in to ${name}`, `Apply Zoom in to ${name}`)) {
        // As 17F shows it: the second Scale key selected, its card open in Properties.
        api.getState().selectKey({ clipId: clip.id, target: { property: "scale" }, at: picked.keys.at(-1)!.at });
      }
    };
    return (
      <>
        <Foot tall title={`Zoom in · ${formatSeconds(picked.keys.at(-1)!.at - picked.keys[0]!.at, fps)}`} actions={<ApplyOrCancel to={name} blocked={blocked} onApply={() => (replacing ? setConfirming(true) : void commit())} onCancel={drop} />}>
          <p>{blocked ?? `Scale from ${picked.keys[0]!.value}% to ${picked.keys.at(-1)!.value}%, as keyframes you can edit.`}</p>
        </Foot>
        {confirming && (
          <DialogFrame
            title={`Replace ${replacing} scale ${replacing === 1 ? "key" : "keys"}?`}
            width={420}
            onClose={() => setConfirming(false)}
            actions={
              <>
                <Button variant="quiet" data-first onClick={() => setConfirming(false)}>
                  Cancel
                </Button>
                <Button variant="primary" onClick={() => void commit()}>
                  Replace
                </Button>
              </>
            }
          >
            <div className={styles.question}>Zoom in sets the scale of {name}. Its other keys stay as they are.</div>
          </DialogFrame>
        )}
      </>
    );
  };
  return (
    <Tool previewing={!!picked} foot={foot()}>
      {clip ? <OnClip name={name} /> : <p className={styles.lead}>Select a video clip to add one. This shows the clip under the playhead.</p>}
      <Tile name="Zoom in" trying={!!picked} on={false} blocked={clip ? (tooShort ?? undefined) : "Select a video clip on the timeline first"} onClick={pick}>
        <Poster asset={asset} />
        <span className={styles.frame} />
      </Tile>
      {clip && !picked && <p className={styles.note}>{tooShort ?? `Moves in to this frame over ${formatSeconds(keys!.at(-1)!.at - keys![0]!.at, fps)}. Adds two scale keys you can change.`}</p>}
    </Tool>
  );
}
