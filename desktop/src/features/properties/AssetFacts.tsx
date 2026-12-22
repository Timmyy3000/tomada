import { formatDuration } from "../../domain/time";
import type { MediaAsset } from "../../domain/types";
import { Fact } from "./parts";

/** What a file is. */
export function AssetFacts({ asset, fps }: { asset: MediaAsset; fps: number }) {
  return (
    <>
      <Fact label="Length">{formatDuration(asset.duration, fps)}</Fact>
      {asset.width && asset.height ? <Fact label="Size">{`${asset.width} × ${asset.height}`}</Fact> : null}
      <Fact label="Sound">{asset.hasAudio ? "Yes" : "No sound"}</Fact>
      {asset.status !== "ready" && <Fact label="Status">{asset.statusDetail ?? asset.status}</Fact>}
    </>
  );
}
