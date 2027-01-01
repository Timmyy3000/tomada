import { scenesIn } from "../../domain/scenes";
import { AudioLines, Film, Image, Plus } from "lucide-react";
import { Button } from "../../components/Button";
import { MenuItem } from "../../components/Menu";
import { groupsOf, pathTo } from "../../domain/layers";
import { LayerIcon } from "../../components/LayerIcon";
import { withLinked } from "../../domain/edits";
import type { MediaAsset, Project } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { AssetFacts } from "./AssetFacts";
import { Fact, Facts, Fold, Head, Item, Items, Main, More, Poster, tenths } from "./parts";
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
  /** 3D scenes that show it on something. */
  const scenes = (seq.layers ?? []).filter((l) => l.shows?.includes(asset.id)).map((l) => pathTo(groupsOf(seq.layers!, fps), l.id).at(-1)!);
  /** Scenes of the film that use it. */
  const inside = scenesIn(seq).filter((s) => s.scene.uses?.includes(asset.id));
  const times = uses.length + scenes.length + inside.length;
  const add = () => void api.getState().insertAtPlayhead(asset.id);
  const { kind, Icon } = KINDS[asset.kind];
  return (
    <>
      <Head picture={<Poster project={project} assetId={asset.id} icon={<Icon size={18} />} />} name={asset.name} detail={`${kind} in Media`}>
        <More name={asset.name}>
          <MenuItem icon={<Plus size={16} />} onClick={add}>
            Add to timeline
          </MenuItem>
        </More>
      </Head>
      <Main>
        <Facts>
          <AssetFacts asset={asset} fps={fps} />
          {times === 0 && <Fact label="On timeline">Not yet</Fact>}
        </Facts>
        <Button className={styles.start} title="Add to the timeline at the playhead" onClick={add}>
          <Plus size={15} aria-hidden />
          Add to timeline
        </Button>
      </Main>
      {times > 0 && (
        <Fold id="uses" title="On the timeline" state={times === 1 ? "Once" : `${times} times`}>
          <Items label="On the timeline">
            {uses.map((c) => (
              <Item key={c.id} name={seq.tracks.find((t) => t.id === c.trackId)?.ref ?? "?"} detail={tenths(c.start, fps)} onClick={() => api.getState().selectClips(withLinked(seq, [c.id]))} />
            ))}
            {scenes.map((b) => (
              <Item key={b.key} icon={<LayerIcon of={b.layers} size={15} />} name={b.label} detail={tenths(b.start, fps)} onClick={() => api.getState().selectLayers(b.layers.map((l) => l.id), b.key)} />
            ))}
            {inside.map(({ n, scene, clip }) => (
              <Item key={clip.id} name={`Scene ${n}, ${scene.name}`} detail={tenths(clip.start, fps)} onClick={() => void api.getState().openScene(scene.id, clip.id)} />
            ))}
          </Items>
        </Fold>
      )}
    </>
  );
}
