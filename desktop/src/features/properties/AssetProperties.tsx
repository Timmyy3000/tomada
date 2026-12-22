import { AudioLines, Film, Image, Plus } from "lucide-react";
import { Button } from "../../components/Button";
import { withLinked } from "../../domain/edits";
import type { MediaAsset, Project } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { AssetFacts } from "./AssetFacts";
import { clock, Fact, Facts, Fold, Head, Item, Items, Main, Poster } from "./parts";
import styles from "./parts.module.css";

const KINDS = { video: { kind: "Video", Icon: Film }, audio: { kind: "Audio", Icon: AudioLines }, image: { kind: "Image", Icon: Image } };

/** A file picked in Media. */
export function AssetProperties({ project, asset }: { project: Project; asset: MediaAsset }) {
  const api = useEditorApi();
  const { sequence: seq } = project;
  const { fps } = seq;
  const order = new Map(seq.tracks.map((t, i) => [t.id, i]));
  // A picture and its linked sound are one use of the file: the picture's.
  const uses = seq.clips
    .filter((c) => c.assetId === asset.id)
    .sort((a, b) => (order.get(a.trackId) ?? 0) - (order.get(b.trackId) ?? 0))
    .filter((c, i, all) => !c.linkId || all.findIndex((x) => x.linkId === c.linkId) === i)
    .sort((a, b) => a.start - b.start);
  const { kind, Icon } = KINDS[asset.kind];
  return (
    <>
      <Head picture={<Poster project={project} assetId={asset.id} icon={<Icon size={18} />} />} name={asset.name} detail={`${kind} in Media`} />
      <Main>
        <Facts>
          <AssetFacts asset={asset} fps={fps} />
          {uses.length === 0 && <Fact label="On timeline">Not yet</Fact>}
        </Facts>
        <Button className={styles.start} title="Add to the timeline at the playhead" onClick={() => void api.getState().insertAtPlayhead(asset.id)}>
          <Plus size={15} aria-hidden />
          Add to timeline
        </Button>
      </Main>
      {uses.length > 0 && (
        <Fold id="uses" title="On the timeline" state={uses.length === 1 ? "Once" : `${uses.length} times`}>
          <Items label="On the timeline">
            {uses.map((c) => (
              <Item key={c.id} name={clock(c.start, fps)} detail={seq.tracks.find((t) => t.id === c.trackId)?.ref} onClick={() => api.getState().selectClips(withLinked(seq, [c.id]))} />
            ))}
          </Items>
        </Fold>
      )}
    </>
  );
}
