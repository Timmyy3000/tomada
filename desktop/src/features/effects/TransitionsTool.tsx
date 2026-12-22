import { useMemo } from "react";
import { ChevronLeft } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { clipName } from "../../domain/clips";
import { formatCompact, framesText } from "../../domain/time";
import { cutOf, cutsOn, defaultSides, newTransitionId, transitionAt, transitionProblem, transitionsOf, type Cut } from "../../domain/transitions";
import type { Id, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { Foot } from "../media/library";
import { useListWindow } from "../media/listWindow";
import { formatSeconds } from "../timeline/editMath";
import { isAudioTrack } from "../timeline/trackStyle";
import styles from "./EffectsPanel.module.css";
import { ApplyOrCancel, Poster, Tile, Tool, useDropPreviews } from "./parts";

const clipOf = (project: Project, id: Id) => project.sequence.clips.find((c) => c.id === id);
const assetOf = (project: Project, id: Id) => project.media.find((m) => m.id === clipOf(project, id)?.assetId);
/** "street.mov to beach-01.mov" */
const cutName = (project: Project, cut: Pick<Cut, "from" | "to">) => [cut.from, cut.to].map((id) => clipName(project.media, clipOf(project, id)!)).join(" to ");

/**
 * Transitions (17C) for a cut: chosen here or with its + on the timeline. A pick previews in the viewer only; Apply
 * makes it one undoable edit, Cancel saves nothing.
 */
export function TransitionsTool() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project)!;
  const { sequence: seq } = project;
  const selectedCut = useEditor((s) => s.selectedCut);
  const selectedTransitionId = useEditor((s) => s.selectedTransitionId);
  const preview = useEditor((s) => s.transitionPreview);
  const drop = useDropPreviews();
  // After Apply the cut's selection becomes its dissolve's: the panel stays on that cut.
  const at = selectedCut ?? transitionsOf(seq).find((t) => t.id === selectedTransitionId);
  const cut = at && cutOf(seq, at.from, at.to);
  if (!cut)
    return (
      <Tool previewing={false}>
        <p className={styles.note}>Which cut? Choose one here, or press + on it in the timeline.</p>
        <Cuts project={project} />
      </Tool>
    );

  const picked = preview && preview.from === cut.from && preview.to === cut.to ? preview : null;
  const existing = transitionAt(seq, cut.from, cut.to);
  const when = formatCompact(cut.at, seq.fps);
  const locked = [cut.from, cut.to].some((id) => seq.tracks.find((t) => t.id === clipOf(project, id)?.trackId)?.locked) ? "The cut is on a locked track." : null;
  const pick = () => {
    const side = defaultSides(seq.fps);
    drop();
    const s = api.getState();
    s.setTransitionPreview({ id: newTransitionId(seq), transition: "dissolve", from: cut.from, to: cut.to, before: side, after: side });
    // The viewer shows the blend at its midpoint: on the timeline, so a source file being previewed gives way.
    if (s.playTarget === "source") s.backToTimeline();
    s.seek(cut.at);
  };
  const back = () => {
    drop();
    api.getState().selectCut(null);
    api.getState().selectTransition(null);
  };
  const foot = () => {
    if (picked) {
      const blocked = api.getState().unsupported("addTransition") ?? transitionProblem(seq, picked) ?? locked;
      const apply = async () => {
        drop();
        if (await api.getState().edit({ type: "addTransition", transition: picked }, `Added a dissolve at ${when}`, `Add dissolve at ${when}`)) api.getState().selectTransition(picked.id);
      };
      return (
        <Foot tall title={`Dissolve · ${formatSeconds(picked.before + picked.after, seq.fps)}`} actions={<ApplyOrCancel to="cut" blocked={blocked} onApply={() => void apply()} onCancel={drop} />}>
          <p>{blocked ?? `Holds ${framesText(picked.before)} at each edge to keep the cut at ${when}.`}</p>
        </Foot>
      );
    }
    if (!existing) return null;
    const blocked = api.getState().unsupported("removeTransition") ?? locked;
    return (
      <Foot
        title={`Dissolve · ${formatSeconds(existing.before + existing.after, seq.fps)}`}
        actions={
          <Button variant="quiet" disabled={!!blocked} title={blocked ?? undefined} onClick={() => void api.getState().edit({ type: "removeTransition", id: existing.id }, `Deleted the dissolve at ${when}`, `Delete dissolve at ${when}`)}>
            Remove
          </Button>
        }
      >
        <p>On the cut at {when}. Drag its edges on the timeline, or change it in Properties.</p>
      </Foot>
    );
  };
  return (
    <Tool previewing={!!picked} foot={foot()}>
      <div className={styles.back}>
        <IconButton label="All cuts" onClick={back}>
          <ChevronLeft size={16} aria-hidden />
        </IconButton>
        <p title={cutName(project, cut)}>{cutName(project, cut)}</p>
        <span className={styles.when}>{when}</span>
      </div>
      <Tile name="Dissolve" trying={!!picked} on={!!existing} blocked={existing ? "It is on this cut already" : undefined} onClick={pick}>
        <Poster asset={assetOf(project, cut.from)} />
        <Poster asset={assetOf(project, cut.to)} className={styles.over} />
      </Tile>
      {!picked && !existing && <p className={styles.note}>The cut stays at {when}. Both clips hold their last picture for a moment while they blend.</p>}
    </Tool>
  );
}

/** Every cut between two pictures, in time order. Only those in view are drawn: a long film has a thousand. */
function Cuts({ project }: { project: Project }) {
  const api = useEditorApi();
  const { sequence: seq } = project;
  const cuts = useMemo(
    () =>
      seq.tracks
        .filter((t) => !isAudioTrack(t) && !t.locked)
        .flatMap((t) => cutsOn(seq, t.id))
        .sort((a, b) => a.at - b.at),
    [seq],
  );
  const drawn = useListWindow(cuts.length, 1, "cuts", "list");
  if (!cuts.length) return <p className={styles.note}>There is no cut yet: two clips have to meet on a picture track.</p>;
  return (
    <ul ref={drawn.attach} className={styles.cuts} aria-label="Cuts">
      {drawn.before > 0 && <li role="presentation" style={{ height: drawn.before }} />}
      {cuts.slice(drawn.from, drawn.to).map((cut) => {
        const on = transitionAt(seq, cut.from, cut.to);
        return (
          <li key={`${cut.from}>${cut.to}`} data-row>
            <button type="button" className={styles.cut} title={cutName(project, cut)} onClick={() => (on ? api.getState().selectTransition(on.id) : api.getState().selectCut({ from: cut.from, to: cut.to }))}>
              <span className={styles.pair}>
                <span>
                  <Poster asset={assetOf(project, cut.from)} />
                </span>
                <span>
                  <Poster asset={assetOf(project, cut.to)} />
                </span>
              </span>
              <span className={styles.cutName}>{cutName(project, cut)}</span>{" "}
              <span className={styles.when}>
                {on && "Dissolve, "}
                {formatCompact(cut.at, seq.fps)}
              </span>
            </button>
          </li>
        );
      })}
      {drawn.after > 0 && <li role="presentation" style={{ height: drawn.after }} />}
    </ul>
  );
}
