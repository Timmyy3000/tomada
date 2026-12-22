import { useState } from "react";
import { Captions, Layers, MousePointer2, Shapes, Type } from "lucide-react";
import { Button } from "../../components/Button";
import { cuesOf } from "../../domain/captions";
import { clipName } from "../../domain/clips";
import { clipEnd, withLinked } from "../../domain/edits";
import { groupsOf } from "../../domain/layers";
import type { Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { ProjectSettingsDialog } from "../home/ProjectSettingsDialog";
import { draftOf, patchOf, rateLabel, type SettingsDraft } from "../home/projectSettings";
import { clipKind } from "./ClipProperties";
import { clock, Fact, Facts, Head, Item, Items, Main } from "./parts";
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
function PlayheadHead({ fps }: { fps: number }) {
  const frame = useEditor((s) => s.frame);
  return <Head picture={<MousePointer2 size={18} />} name="Under the playhead" detail={`${clock(frame, fps)}, nothing selected`} />;
}

/** Nothing selected: what could be, and what the film is. */
export function NothingSelected({ project }: { project: Project }) {
  const api = useEditorApi();
  const [settings, setSettings] = useState<SettingsDraft | null>(null);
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
      <PlayheadHead fps={seq.fps} />
      <Main>
        {cue || layers.length || clips.length ? (
          <Items label="Under the playhead">
            {cue && <Item icon={<Captions size={15} aria-hidden />} name={cue.text} detail="Caption" onClick={() => s().selectCue(cue.id)} />}
            {layers.map((b) => {
              const text = b.layers.some((l) => l.kind === "text");
              const Icon = b.items ? Layers : text ? Type : Shapes;
              return <Item key={b.key} icon={<Icon size={15} aria-hidden />} name={b.label} detail={b.items ? "Group" : text ? "Text" : "Graphic"} onClick={() => s().selectLayers(b.layers.map((l) => l.id))} />;
            })}
            {clips.map((c) => {
              const { kind, Icon } = clipKind(project, c);
              return <Item key={c.id} icon={<Icon size={15} aria-hidden />} name={clipName(media, c, "Clip")} detail={kind} onClick={() => s().selectClips(withLinked(seq, [c.id]))} />;
            })}
          </Items>
        ) : (
          <p className={`${styles.why} ${styles.dim}`}>Nothing here.</p>
        )}
      </Main>
      <section className={styles.foot} aria-labelledby="props-film">
        <h3 id="props-film" className={styles.footTitle}>
          Film
        </h3>
        <Facts>
          <Fact label="Size">{`${seq.frame.width} × ${seq.frame.height}`}</Fact>
          <Fact label="Frame rate">{rateLabel(seq.rate ?? String(seq.fps))}</Fact>
        </Facts>
        <Button className={styles.start} onClick={() => setSettings(draftOf(project.name, seq))}>
          Project settings
        </Button>
      </section>
      {settings && (
        <ProjectSettingsDialog
          mode="edit"
          initial={settings}
          onSubmit={async (d) => {
            await s().saveSettings(patchOf(settings, d));
            setSettings(null);
          }}
          onClose={() => setSettings(null)}
        />
      )}
    </>
  );
}
