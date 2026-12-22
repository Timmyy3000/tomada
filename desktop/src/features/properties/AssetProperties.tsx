import { formatDuration } from "../../domain/time";
import type { MediaAsset, Project } from "../../domain/types";
import { Row } from "./parts";
import styles from "./PropertiesPanel.module.css";

export function AssetRows({ asset, fps }: { asset: MediaAsset; fps: number }) {
  return (
    <>
      <Row label="Length">{formatDuration(asset.duration, fps)}</Row>
      {asset.width && asset.height ? <Row label="Size">{`${asset.width} × ${asset.height}`}</Row> : null}
      <Row label="Sound">{asset.hasAudio ? "Yes" : "No sound"}</Row>
      {asset.status !== "ready" && <Row label="Status">{asset.statusDetail ?? asset.status}</Row>}
    </>
  );
}

export function AssetProperties({ project, asset }: { project: Project; asset: MediaAsset }) {
  const uses = new Set(project.sequence.clips.filter((c) => c.assetId === asset.id).map((c) => c.linkId ?? c.id)).size;
  return (
    <>
      <header className={styles.header}>
        <h2 className={`${styles.name} selectable`} title={asset.name}>
          {asset.name}
        </h2>
        <span className={styles.meta}>{asset.kind === "audio" ? "Audio" : asset.kind === "image" ? "Image" : "Video"} in the media list</span>
      </header>
      <section className={styles.section}>
        <dl className={styles.list}>
          <AssetRows asset={asset} fps={project.sequence.fps} />
        </dl>
        <p className={styles.hint}>{uses === 0 ? "Not on the timeline yet" : uses === 1 ? "Used once on the timeline" : `Used ${uses} times on the timeline`}</p>
      </section>
    </>
  );
}
