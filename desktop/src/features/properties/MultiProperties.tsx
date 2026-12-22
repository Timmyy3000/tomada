import { Layers, Trash2 } from "lucide-react";
import { MenuItem } from "../../components/Menu";
import { formatTenths } from "../../domain/captions";
import { clipName } from "../../domain/clips";
import { clipEnd, withLinked } from "../../domain/edits";
import type { Clip, Project } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { clipKind } from "./ClipProperties";
import { clock, Fact, Facts, Fold, Head, Item, Items, More, seconds } from "./parts";
import styles from "./parts.module.css";

/** Several clips. A picture and its linked sound are one of `count`. */
export function MultiProperties({ project, clips, count }: { project: Project; clips: Clip[]; count: number }) {
  const api = useEditorApi();
  const { sequence: seq, media } = project;
  const { fps } = seq;
  const start = Math.min(...clips.map((c) => c.start));
  const end = Math.max(...clips.map(clipEnd));
  const order = new Map(seq.tracks.map((t, i) => [t.id, i]));
  const height = (c: Clip) => order.get(c.trackId) ?? 0;
  // The picture stands for its sound.
  const each = [...clips].sort((a, b) => height(a) - height(b)).filter((c, i, all) => !c.linkId || all.findIndex((x) => x.linkId === c.linkId) === i);
  each.sort((a, b) => a.start - b.start || height(a) - height(b));
  const name = `${count} clips selected`;
  return (
    <>
      <Head picture={<Layers size={18} />} name={name} detail={`${formatTenths(start, fps)} to ${formatTenths(end, fps)}`}>
        <More name={name}>
          <MenuItem icon={<Trash2 size={16} />} danger keys="Del" onClick={() => void api.getState().edit({ type: "delete", clipIds: clips.map((c) => c.id) }, `Deleted ${count} clips`, `Delete ${count} clips`)}>
            Delete clips
          </MenuItem>
        </More>
      </Head>
      <Fold id="selected" title="Selected" state={count}>
        <Items label="Selected">
          {each.map((c) => {
            const { kind, Icon } = clipKind(project, c);
            return <Item key={c.id} icon={<Icon size={15} aria-hidden />} name={clipName(media, c, "Clip")} detail={`${kind}, ${clock(c.start, fps)}`} onClick={() => api.getState().selectClips(withLinked(seq, [c.id]))} />;
          })}
        </Items>
      </Fold>
      <Fold id="time" title="Time" state={seconds(end - start, fps)}>
        <Facts>
          <Fact label="From">
            <span className={styles.time}>{clock(start, fps)}</span>
          </Fact>
          <Fact label="To">
            <span className={styles.time}>{clock(end, fps)}</span>
          </Fact>
          <Fact label="Total span">
            <span className={styles.time}>{seconds(end - start, fps)}</span>
          </Fact>
        </Facts>
      </Fold>
    </>
  );
}
