import { useEffect, useRef } from "react";
import { note } from "../../adapter/host/note";
import type { ShownPicture } from "./useEnginePicture";

/** What the viewer has on screen, by where it comes from. */
export type OnScreen = "nothing" | "live" | "source file" | "still" | "prepared part" | "video" | "image" | "audio";

/**
 * Whether playing waits for a picture. `held`: the last picture still lies under the new one, which it also does for a
 * moment once that has its first frame (`presented`): the film goes on then, and nothing stands still.
 */
export const standsStill = (forward: boolean, holding: boolean, held: boolean, presented: boolean): boolean => forward && (holding || (held && !presented));

/** Shorter than this nobody sees a picture stand still (ms). */
const SEEN_MS = 50;

/** Notes in the app's log what the picture comes from whenever that changes, how long it stood still, and what couldn't be drawn. */
export function usePictureLog(what: OnScreen, playing: boolean, waits: boolean, missing: ShownPicture["missing"]) {
  const was = useRef<OnScreen | null>(null);
  useEffect(() => {
    if (was.current !== what) note(`picture: ${was.current ? `${was.current} to ` : ""}${what}${playing ? ", playing" : ""}`);
    was.current = what;
  }, [what]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!waits) return;
    const from = performance.now();
    return () => {
      const ms = Math.round(performance.now() - from);
      if (ms >= SEEN_MS) note(`picture stood still for ${ms} ms while playing`);
    };
  }, [waits]);

  const failed = typeof missing === "object" ? missing : null;
  useEffect(() => {
    if (failed) note(`picture error: ${failed.code ?? "no code"}`);
  }, [failed]);
}
