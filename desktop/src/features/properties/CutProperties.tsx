import { Blend, Film, Scissors, Trash2 } from "lucide-react";
import { MenuItem } from "../../components/Menu";
import { Tabs } from "../../components/Tabs";
import { clipName } from "../../domain/clips";
import { withLinked } from "../../domain/edits";
import { formatCompact } from "../../domain/time";
import { cutOf, defaultSides, newTransitionId, spanOf, transitionProblem } from "../../domain/transitions";
import type { Clip, Id, Project, Transition } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { clock, Fact, Facts, Head, Item, Items, Main, More, Poster, Seconds, Why } from "./parts";
import styles from "./parts.module.css";

/** A cut, picked with its + (17C), or the dissolve on it (17D): one or the other is a choice here. A dissolve's edges are dragged on the timeline. */
export function CutProperties({ project, cut: { from: a, to: b }, transition: t }: { project: Project; cut: { from: Id; to: Id }; transition?: Transition | undefined }) {
  const api = useEditorApi();
  const { sequence: seq } = project;
  const { fps } = seq;
  const cut = { from: a, to: b };
  const c = cutOf(seq, a, b);
  const from = seq.clips.find((x) => x.id === a);
  const to = seq.clips.find((x) => x.id === b);
  if (!c || !from || !to) return null;
  const at = formatCompact(c.at, fps);
  const side = defaultSides(fps);
  const added: Transition = { id: newTransitionId(seq), transition: "dissolve", ...cut, before: side, after: side };
  const locked = seq.tracks.find((tr) => tr.id === c.trackId)?.locked;
  const blocked = (t ? api.getState().unsupported("removeTransition") : (api.getState().unsupported("addTransition") ?? transitionProblem(seq, added))) ?? (locked ? "The cut is on a locked track." : null);
  const span = t && spanOf(c, t);

  const change = async (to: "cut" | "dissolve") => {
    const s = api.getState();
    if (to === "dissolve") {
      if (await s.edit({ type: "addTransition", transition: added }, `Added a dissolve at ${at}`, `Add dissolve at ${at}`)) s.selectTransition(added.id);
    } else if (t && (await s.edit({ type: "removeTransition", id: t.id }, `Deleted the dissolve at ${at}`, `Delete dissolve at ${at}`))) s.selectCut(cut);
  };
  const line = (clip: Clip, does: string) => (
    <Item icon={<Film size={15} aria-hidden />} name={clipName(project.media, clip, "clip")} detail={does} onClick={() => api.getState().selectClips(withLinked(seq, [clip.id]))} />
  );
  return (
    <>
      <Head picture={t ? <Blend size={18} /> : <Scissors size={18} />} name={t ? "Dissolve" : "Cut"} detail={span ? `${clock(span.start, fps)} to ${clock(span.end, fps)}` : clock(c.at, fps)}>
        <More name={t ? "the dissolve" : "the cut"}>
          {t ? (
            <MenuItem icon={<Trash2 size={16} />} danger reason={blocked} onClick={() => void change("cut")}>
              Delete dissolve
            </MenuItem>
          ) : (
            <MenuItem icon={<Blend size={16} />} reason={blocked} onClick={() => void change("dissolve")}>
              Add dissolve
            </MenuItem>
          )}
        </More>
      </Head>
      <Main>
        <div className={styles.pair} aria-hidden>
          {[from, to].map((clip) => (
            <span key={clip.id}>
              <Poster project={project} assetId={clip.assetId} />
            </span>
          ))}
          {t && <span className={styles.across}>
              <i />
            </span>}
        </div>
        <Tabs
          choice
          className={styles.choice}
          label="At this cut"
          value={t ? "dissolve" : "cut"}
          options={[
            { value: "cut", label: "Cut" },
            { value: "dissolve", label: "Dissolve" },
          ]}
          disabled={!!blocked}
          onChange={(v) => void change(v)}
        />
        <Why>{blocked}</Why>
        {t && (
          <Facts>
            <Fact label="Length">
              <Seconds frames={t.before + t.after} fps={fps} data-testid="transition-length" />
            </Fact>
            <Fact label="Before cut">
              <Seconds frames={t.before} fps={fps} />
            </Fact>
            <Fact label="After cut">
              <Seconds frames={t.after} fps={fps} />
            </Fact>
          </Facts>
        )}
      </Main>
      <div className={styles.foot}>
        <Items label="Its clips">
          {line(from, t ? "fades out" : "ends here")}
          {line(to, t ? "fades in" : "starts here")}
        </Items>
      </div>
    </>
  );
}
