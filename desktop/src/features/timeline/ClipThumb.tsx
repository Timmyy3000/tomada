import { Film, ImageOff } from "lucide-react";
import { useState } from "react";
import type { MediaAsset } from "../../domain/types";
import { usePoster } from "../media/posters";
import { useEngineDraws } from "../media/UnplayableMark";
import styles from "./Timeline.module.css";

/**
 * A clip's picture along its whole length: the poster frame, from the same source as the Media panel; a film frame while
 * it's drawn, "No preview" if it can't be. Cached per file, so zoom and scroll never decode again, and one background
 * repeated by the browser, so a long clip costs what a short one does.
 */
export function ClipThumb({ asset }: { asset: MediaAsset | undefined }) {
  const poster = usePoster(asset);
  const [broken, setBroken] = useState<string | null>(null);
  // Only the thumbnail is missing where the engine draws the picture: a plain film frame, not a warning.
  const drawn = useEngineDraws() && asset?.status === "ready";
  if (!asset || poster.state === "audio") return null;
  const state = poster.state === "ready" && broken === poster.url ? "failed" : poster.state;
  if (poster.state === "ready" && state === "ready") {
    return (
      <span className={styles.thumb} style={{ backgroundImage: `url("${poster.url}")` }} aria-hidden>
        {/* A background doesn't say when its picture is broken. */}
        <img src={poster.url} alt="" hidden onError={() => setBroken(poster.url)} />
      </span>
    );
  }
  return (
    <span className={[styles.thumb, styles.thumbEmpty].join(" ")} data-state={state} aria-hidden title={state === "failed" && !drawn ? "No preview" : undefined}>
      {state === "loading" || drawn ? <Film size={12} /> : <ImageOff size={12} />}
    </span>
  );
}
