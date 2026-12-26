import type { ReactNode } from "react";
import { Captions, Layers, MousePointer2, Settings } from "lucide-react";
import { LayerIcon, mainly, whatMainly } from "../../components/LayerIcon";
import { MenuItem } from "../../components/Menu";
import { cuesOf } from "../../domain/captions";
import { clipName } from "../../domain/clips";
import { clipEnd, withLinked } from "../../domain/edits";
import { groupsOf } from "../../domain/layers";
import type { Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { rateLabel } from "../home/projectSettings";
import { clipKind } from "./ClipProperties";
import { clock, Fact, Facts, Head, Item, Items, Main, More, Value, Why } from "./parts";
import styles from "./parts.module.css";

/** What is on at `frame`, the topmost first: each to select. */
function underPlayhead(project: Project, frame: number) {
  const { sequence: seq } = project;
  const on = (x: { start: number; end: number }) => x.start <= frame && frame < x.end;
  const cue = cuesOf(seq).find(on);
  const layers = groupsOf(seq.layers ?? [], seq.fps).filter(on).reverse();
  const clips = seq.tracks
    .flatMap((t) => seq.clips.filter((c) => c.trackId === t.id && on({ start: c.start, end: clipEnd(c) })))
    // A picture stands for its linked sound.
    .filter((c, i, all) => !c.linkId || all.findIndex((x) => x.linkId === c.linkId) === i);
  return { cue, layers, clips };
}

/** Its own, so that playing draws only the time anew. */
function PlayheadHead({ fps, children }: { fps: number; children: ReactNode }) {
  const frame = useEditor((s) => s.frame);
  return <Head picture={<MousePointer2 size={18} />} name="Under the playhead" detail={`${clock(frame, fps)}, nothing selected`}>{children}</Head>;
}

/** Nothing selected: what could be, and what the film is. */
export function NothingSelected({ project }: { project: Project }) {
  const api = useEditorApi();
  const { sequence: seq, media } = project;
  // Said in one word, so that a frame on which nothing comes or goes draws nothing.
  useEditor((s) => {
    const u = underPlayhead(project, s.frame);
    return [u.cue?.id, ...u.layers.map((b) => b.key), ...u.clips.map((c) => c.id)].join("|");
  });
  const { cue, layers, clips } = underPlayhead(project, api.getState().frame);
  const s = api.getState;
  return (
    <>
      <PlayheadHead fps={seq.fps}>
        <More name="the film">
          <MenuItem icon={<Settings size={16} />} onClick={() => s().openSettings("project")}>
            Project settings
          </MenuItem>
        </More>
      </PlayheadHead>
      <Main>
        {cue || layers.length || clips.length ? (
          <Items label="Under the playhead">
            {cue && <Item icon={<Captions size={15} aria-hidden />} name={cue.text} detail="Caption" onClick={() => s().selectCue(cue.id)} />}
            {layers.map((b) => {
              const group = b.items && !b.layers.every((l) => l.kind === "text");
              return <Item key={b.key} icon={group ? <Layers size={15} aria-hidden /> : <LayerIcon of={mainly(b.layers)} size={15} />} name={b.label} detail={b.items ? "Group" : whatMainly(b.layers)} onClick={() => s().selectLayers(b.layers.map((l) => l.id), b.key)} />;
            })}
            {clips.map((c) => {
              const { kind, Icon } = clipKind(project, c);
              return <Item key={c.id} icon={<Icon size={15} aria-hidden />} name={clipName(media, c, "Clip")} detail={kind} onClick={() => s().selectClips(withLinked(seq, [c.id]))} />;
            })}
          </Items>
        ) : (
          <Why>Nothing here.</Why>
        )}
      </Main>
      <section className={styles.foot} aria-labelledby="props-film">
        <h3 id="props-film" className={styles.footTitle}>
          Film
        </h3>
        <Facts>
          <Fact label="Size">
            <Value wide>{`${seq.frame.width} × ${seq.frame.height}`}</Value>
          </Fact>
          <Fact label="Frame rate">
            <Value wide>{rateLabel(seq.rate ?? String(seq.fps))}</Value>
          </Fact>
        </Facts>
      </section>
    </>
  );
}
