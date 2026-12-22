import { Film, ImageOff } from "lucide-react";
import { useState } from "react";
import type { MediaAsset } from "../../domain/types";
import { usePoster } from "../media/posters";
import { useEngineDraws } from "../media/UnplayableMark";
import styles from "./Timeline.module.css";

/** The clip's poster frame, same source as the Media panel: a film frame while it's drawn, "No preview" if it can't be. Cached per file, so zoom and scroll never decode again. */
export function ClipThumb({ asset }: { asset: MediaAsset | undefined }) {
  const poster = usePoster(asset);
  const [broken, setBroken] = useState<string | null>(null);
  // Only the thumbnail is missing where the engine draws the picture: a plain film frame, not a warning.
  const drawn = useEngineDraws() && asset?.status === "ready";
  if (!asset || poster.state === "audio") return null;
  const state = poster.state === "ready" && broken === poster.url ? "failed" : poster.state;
  if (poster.state === "ready" && state === "ready") {
    return <img className={styles.thumb} src={poster.url} alt="" draggable={false} onError={() => setBroken(poster.url)} />;
  }
  return (
    <span className={[styles.thumb, styles.thumbEmpty].join(" ")} data-state={state} aria-hidden title={state === "failed" && !drawn ? "No preview" : undefined}>
      {state === "loading" || drawn ? <Film size={12} /> : <ImageOff size={12} />}
    </span>
  );
}
