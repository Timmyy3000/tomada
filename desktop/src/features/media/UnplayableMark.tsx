import { MonitorX, VolumeX } from "lucide-react";
import { useContext } from "react";
import { useUnplayable, type Unplayable } from "../../adapter/playability";
import type { MediaAsset } from "../../domain/types";
import { StoreContext } from "../../state/store";

/** Whether the engine draws, on the timeline, files the web view can't decode (features/viewer/useEnginePicture.ts). */
export const useEngineDraws = () => !!useContext(StoreContext)?.getState().client.enginePicture;

/**
 * Why this computer can't preview a file, if it can't. Null for a picture the engine draws: it shows in the viewer like
 * any other. A file's own sound still can't play.
 */
export function useCantPlay(asset: MediaAsset | undefined): Unplayable | null {
  const problem = useUnplayable(asset);
  const drawn = useEngineDraws();
  return !problem || (drawn && (problem.part === "picture" || (problem.part === "file" && !asset?.hasAudio))) ? null : problem;
}

/** A small mark for media this computer can't preview, with the reason and fix as its tooltip. Nothing otherwise. */
export function UnplayableMark({ asset, className, size = 12 }: { asset: MediaAsset | undefined; className?: string | undefined; size?: number }) {
  const problem = useCantPlay(asset);
  if (!problem) return null;
  const label = problem.part === "sound" ? "Sound can’t play here" : "Can’t preview here";
  const Icon = problem.part === "sound" ? VolumeX : MonitorX;
  return (
    <span className={className} data-unplayable={problem.part} title={`${label}. ${problem.reason} ${problem.fix}`} role="img" aria-label={`${label}. ${problem.reason}`}>
      <Icon size={size} aria-hidden />
    </span>
  );
}
