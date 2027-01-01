import type { CSSProperties, ReactNode } from "react";
import { LogIn } from "lucide-react";
import { beyond, type PlacedScene } from "../../domain/scenes";
import { useScenePicture } from "./useScenePicture";
import { timeToX } from "../timeline/timelineMath";
import css from "./Scenes.module.css";

const KINDS = ["text", "graphic", "picture", "sound"] as const;
/** Narrower than these, a block has no room for its name, its number, or a word on a button. */
const NAME_PX = 46;
const NUMBER_PX = 14;
const WORD_PX = 76;

export const tenth = (frames: number, fps: number) => `${(Math.abs(frames) / fps).toFixed(1)} s`;
/** What pressing Fit does to the film. */
export const fitSays = (more: number, fps: number) => `Fit: moves what comes after ${more > 0 ? "" : "back "}by ${tenth(more, fps)}`;

/**
 * A scene in its clip on the timeline: a case with a number, a name and one picture, so that it isn't taken for a video.
 * With room for it, lines show where things lie inside. Shorter than its place is said in amber, for the film shows
 * nothing there; longer is said quietly, for that is a choice as often as not.
 */
export function SceneFace({ of, dur, ppf, width, height, fps, lively, lit, onOpen, onFit }: { of: PlacedScene; dur: number; ppf: number; width: number; height: number; fps: number; /** Pointed at or selected: it shows how to go in. */ lively: boolean; lit?: ReactNode; onOpen: () => void; onFit: () => void }) {
  const { scene, n, clip } = of;
  const shot = useScenePicture(scene);
  const empty = scene.runs === 0;
  // As the place is while it is being trimmed.
  const more = beyond({ scene, clip }) + clip.duration - dur;
  const picture = ((height - 18) * 16) / 9;
  const wide = width >= picture + 24;
  const button = (act: () => void) => ({ type: "button" as const, tabIndex: -1, onPointerDown: (e: React.PointerEvent) => e.stopPropagation(), onDoubleClick: (e: React.MouseEvent) => e.stopPropagation(), onClick: act });
  return (
    <span className={css.face} data-empty={empty || undefined}>
      <span className={css.body} aria-hidden>
        {shot && !empty && <span className={css.picture} data-fills={!wide || undefined} style={{ backgroundImage: `url("${shot}")` }} />}
        {empty && width >= 60 && <span className={css.none}>Empty</span>}
        {wide && scene.inside && (
          <span className={css.inside}>
            {scene.inside.flatMap((row, i) =>
              row.map(([a, b]) => {
                const [from, to] = [Math.max(0, a - clip.sourceIn), Math.min(dur, b - clip.sourceIn)];
                return to > from && <i key={`${i}:${a}`} data-kind={KINDS[i]} style={{ left: `${(from / dur) * 100}%`, width: `${((to - from) / dur) * 100}%`, top: `${i * 25 + 2}%` } as CSSProperties} />;
              }),
            )}
          </span>
        )}
      </span>
      {!empty && more < 0 && <span className={css.bare} style={{ width: timeToX(-more, ppf) }} aria-hidden />}
      {!empty && more !== 0 ? (
        width >= 26 && (
          <button {...button(onFit)} className={css.fit} data-longer={more > 0 || undefined} title={fitSays(more, fps)} aria-label={`${fitSays(more, fps)}, scene ${n}`}>
            {width >= NAME_PX ? `${more > 0 ? "+" : "−"}${tenth(more, fps)}` : more > 0 ? "+" : "!"}
          </button>
        )
      ) : (
        lively &&
        width >= 26 && (
          <button {...button(onOpen)} className={css.open} data-small={width < WORD_PX || undefined} title="Open scene  Enter" aria-label={`Open scene ${n}`}>
            <LogIn size={12} strokeWidth={2.4} aria-hidden />
            {width >= WORD_PX && "Open"}
          </button>
        )
      )}
      {/* What an agent just changed turns the name's row white, and the name after it dark: so it comes last here, and first to the eye. */}
      {lit}
      <span className={css.head} data-slim={width < 34 || undefined}>
        {width >= NUMBER_PX && <span className={css.n}>{n}</span>}
        {width >= NAME_PX && <span className={css.name}>{scene.name}</span>}
      </span>
    </span>
  );
}
