import { Button } from "../../components/Button";
import { PropertyRow } from "../../components/Section";
import { clipName } from "../../domain/clips";
import { withLinked } from "../../domain/edits";
import type { Id, Project } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import css from "./LayerProperties.module.css";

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
