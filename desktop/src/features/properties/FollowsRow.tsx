import { Button } from "../../components/Button";
import { PropertyRow } from "../../components/Section";
import { clipName } from "../../domain/clips";
import { withLinked } from "../../domain/edits";
import { barsFor, groupsOf } from "../../domain/layers";
import type { Id, Project, Sequence } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import css from "./LayerProperties.module.css";
import { Why } from "./parts";

/**
 * The 3D scene at a point of which a layer or a group is held, to select, and the way to let go. `withGroup`: it is held
 * with a group round it, and that is let go of in the group's own Properties.
 */
export function HeldRow({ seq, scene, withGroup, disabled, onLetGo }: { seq: Pick<Sequence, "layers" | "fps">; scene: Id; withGroup: boolean; disabled: boolean; onLetGo: () => void }) {
  const api = useEditorApi();
  const bar = barsFor(groupsOf(seq.layers ?? [], seq.fps), [scene])?.at(-1);
  const name = bar?.label ?? "a 3D scene";
  return (
    <>
      <PropertyRow label="Held in">
        <Button variant="quiet" className={css.parent} title={`Select the 3D scene ${name}`} disabled={!bar} onClick={() => bar && api.getState().selectLayers(bar.layers.map((l) => l.id), bar.key)}>
          <span>{name}</span>
        </Button>
        {!withGroup && (
          <Button title="It goes back to where it was before it was held" disabled={disabled} onClick={onLetGo}>
            Let go
          </Button>
        )}
      </PropertyRow>
      <Why>{withGroup ? "Its group is held at a point in the 3D scene and goes with the camera. Let go in the group’s Properties." : "It stays at its point in the 3D scene as the camera moves. Let go of it to move it by hand."}</Why>
    </>
  );
}

/** The clip that a layer or a group sticks to, to select. Nothing once that clip is gone: its keys are its own then. */
export function FollowsRow({ project, of }: { project: Pick<Project, "sequence" | "media">; of: Id | undefined }) {
  const api = useEditorApi();
  const { sequence: seq, media } = project;
  const clip = of === undefined ? undefined : seq.clips.find((c) => c.id === of);
  if (!clip) return null;
  return (
    <PropertyRow label="Follows">
      <Button variant="quiet" className={css.parent} title={`Select ${clipName(media, clip, "the clip")}. Ask the chat to follow it again after you move or cut it.`} onClick={() => api.getState().selectClips(withLinked(seq, [clip.id]))}>
        <span>{clipName(media, clip, "A clip")}</span>
      </Button>
    </PropertyRow>
  );
}
