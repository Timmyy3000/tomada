import { MonitorX, VolumeX } from "lucide-react";
import { useUnplayable } from "../../adapter/playability";
import type { MediaAsset } from "../../domain/types";

/** A small mark for media this computer can't preview, with the reason and fix as its tooltip. Nothing otherwise. */
export function UnplayableMark({ asset, className, size = 12 }: { asset: MediaAsset | undefined; className?: string | undefined; size?: number }) {
  const problem = useUnplayable(asset);
  if (!problem) return null;
  const label = problem.part === "sound" ? "Sound can't play here" : "Can't preview here";
  const Icon = problem.part === "sound" ? VolumeX : MonitorX;
  return (
    <span className={className} data-unplayable={problem.part} title={`${label}. ${problem.reason} ${problem.fix}`} role="img" aria-label={`${label}. ${problem.reason}`}>
      <Icon size={size} aria-hidden />
    </span>
  );
}
