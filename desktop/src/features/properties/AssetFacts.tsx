import { formatRuler } from "../../domain/time";
import type { MediaAsset } from "../../domain/types";
import { Fact } from "./parts";

/** What a file is. */
export function AssetFacts({ asset, fps }: { asset: MediaAsset; fps: number }) {
  return (
    <>
      {asset.kind !== "image" && <Fact label="Length">{formatRuler(asset.duration, fps)}</Fact>}
      {asset.width && asset.height ? <Fact label="Size">{`${asset.width} × ${asset.height}`}</Fact> : null}
      {asset.kind !== "image" && <Fact label="Sound">{asset.hasAudio ? "Yes" : "No"}</Fact>}
      {asset.status !== "ready" && <Fact label="Status">{asset.statusDetail ?? asset.status}</Fact>}
    </>
  );
}

/** The same in one line of text, for a tooltip. */
export const factsOf = (asset: MediaAsset, fps: number) => [asset.kind !== "image" && formatRuler(asset.duration, fps), asset.width && asset.height && `${asset.width} × ${asset.height}`, asset.kind !== "image" && (asset.hasAudio ? "with sound" : "no sound")].filter(Boolean).join(", ");
