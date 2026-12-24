import { Layers, Trash2 } from "lucide-react";
import { keyLabel } from "../../platform";
import { Button } from "../../components/Button";
import { MenuItem } from "../../components/Menu";
import { clipName } from "../../domain/clips";
import { clipEnd, withLinked } from "../../domain/edits";
import { pairPlan } from "../../domain/pairs";
import type { Clip, Project } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { partIn } from "../../domain/parts";
import { groupChosen } from "../timeline/partEdits";
import { clipKind } from "./ClipProperties";
import { GroupThem } from "./GroupRow";
import { clock, Fact, Facts, Fold, Head, Item, Items, Main, More, pairFrom, seconds, Seconds, tenths, Value } from "./parts";
import styles from "./parts.module.css";

/** Several clips. A picture and its linked sound are one of `count`. */
export function MultiProperties({ project, clips, count }: { project: Project; clips: Clip[]; count: number }) {
  const api = useEditorApi();
  const { sequence: seq, media } = project;
  const { fps } = seq;
  const start = Math.min(...clips.map((c) => c.start));
  const end = Math.max(...clips.map(clipEnd));
  const pair = pairPlan(seq, clips.map((c) => c.id));
  const order = new Map(seq.tracks.map((t, i) => [t.id, i]));
  const height = (c: Clip) => order.get(c.trackId) ?? 0;
  // The picture stands for its sound.
  const each = [...clips].sort((a, b) => height(a) - height(b)).filter((c, i, all) => !c.linkId || all.findIndex((x) => x.linkId === c.linkId) === i);
  each.sort((a, b) => a.start - b.start || height(a) - height(b));
  // Of one kind they are told apart by when they are on; of several, by what they are.
  const kinds = [...new Set(each.map((c) => clipKind(project, c).kind))];
  const alike = kinds.length === 1;
  const name = alike ? `${count} clips` : `${count} selected`;
  const { Icon: Alike } = clipKind(project, each[0]!);
  return (
    <>
      <Head picture={alike ? <Alike size={18} /> : <Layers size={18} />} name={name} detail={alike ? `${tenths(start, fps)} to ${tenths(end, fps)}` : kinds.map((k, i) => (i ? k.toLowerCase() : k)).join(", ").replace(/, ([^,]*)$/, " and $1")}>
        <More name={name}>
          <MenuItem icon={<Trash2 size={16} />} danger keys="Del" onClick={() => void api.getState().edit({ type: "delete", clipIds: clips.map((c) => c.id) }, `Deleted ${count} clips`, `Delete ${count} clips`)}>
            Delete clips
          </MenuItem>
        </More>
      </Head>
      <Main>
        {pair?.linked && !api.getState().unsupported("link") && (
          <div className={styles.unlock}>
            <span>A picture and a sound</span>
            <Button title={`What you do to one is done to both  ${keyLabel("Ctrl+L")}`} onClick={(e) => void pairFrom(e.currentTarget, pair.ids[0]!)}>
              Link them
            </Button>
          </div>
        )}
        {count > 1 && !clips.some((c) => partIn(seq, c.group)) && !api.getState().unsupported("group") && <GroupThem onGroup={() => void groupChosen(api)} />}
      </Main>
      <Fold id="selected" title="Selected" state={count}>
        <Items label="Selected">
          {each.map((c) => {
            const { kind, Icon } = clipKind(project, c);
            return <Item key={c.id} icon={alike ? undefined : <Icon size={15} aria-hidden />} name={clipName(media, c, "Clip")} detail={alike ? clock(c.start, fps) : kind} onClick={() => api.getState().selectClips(withLinked(seq, [c.id]))} />;
          })}
        </Items>
      </Fold>
      <Fold id="time" title="Time" state={seconds(end - start, fps)}>
        <Facts>
          <Fact label="From">
            <Value>{clock(start, fps)}</Value>
          </Fact>
          <Fact label="To">
            <Value>{clock(end, fps)}</Value>
          </Fact>
          <Fact label="Total span">
            <Seconds frames={end - start} fps={fps} />
          </Fact>
        </Facts>
      </Fold>
    </>
  );
}
