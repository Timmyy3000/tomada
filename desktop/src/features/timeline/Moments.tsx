import type { PointerEvent as ReactPointerEvent } from "react";
import type { Layer } from "../../domain/layers";
import { isLost, momentSays, momentsOn, type Hangs, type Moment } from "../../domain/moments";
import type { Frames } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { clock } from "./names";
import { timeToX } from "./timelineMath";
import css from "./Moments.module.css";

/** Room a name gets at most, and the least it is written in. */
const MOST = 120;
const LEAST = 22;
/** About how wide a name is. ponytail: guessed from its letters, so that nothing is measured while the timeline scrolls. */
const wide = (name: string) => Math.min(MOST, Math.ceil([...name].length * 6.4) + 14);

/** Where each name goes on the ruler: up to the next one, and only its mark where that leaves no room. */
export function momentPlaces(moments: readonly Moment[], ppf: number): { moment: Moment; x: number; width: number }[] {
  return moments.map((moment, i) => {
    const x = timeToX(moment.at, ppf);
    const next = moments.slice(i + 1).find((m) => m.at > moment.at);
    const room = next ? timeToX(next.at, ppf) - x - 3 : Infinity;
    // Two at one time: the last has the name's place, and says both.
    const width = moments[i + 1]?.at === moment.at ? 0 : Math.min(wide(moment.id), room);
    return { moment, x, width: width < LEAST ? 0 : width };
  });
}

/** The names of times, on the ruler. A press goes to the time, as anywhere on it. */
export function MomentMarks({ moments, ppf, fps, x0, x1 }: { moments: readonly Moment[]; ppf: number; fps: number; x0: number; x1: number }) {
  const api = useEditorApi();
  const go = (e: ReactPointerEvent, at: Frames) => {
    if (e.button !== 0 || api.getState().picking) return;
    e.stopPropagation(); // the ruler would go to where the pointer is, not to the moment
    api.getState().seek(at);
  };
  return momentPlaces(moments, ppf)
    .filter((p) => p.x + MOST >= x0 && p.x <= x1)
    .map(({ moment, x, width }) => {
      const here = moments.filter((m) => m.at === moment.at);
      return (
        <span key={moment.id} className={css.moment} style={{ left: x }} data-moment={moment.id} data-lost={here.some((m) => m.lost) || undefined} title={`${here.map(momentSays).join("\n")}\n${clock(moment.at, fps)}`} onPointerDown={(e) => go(e, moment.at)}>
          {width > 0 && (
            <span className={css.name} style={{ maxWidth: width }}>
              {here.map((m) => m.id).join(", ")}
            </span>
          )}
        </span>
      );
    });
}

/** What of these layers hangs on a moment: a line where one starts on it, and its keys. */
export function Ties({ of, start, by, ppf }: { of: readonly Layer[]; start: Frames; by: Frames; ppf: number }) {
  const lost = useLost();
  const begins = of.filter((l) => l.startsOn);
  if (!begins.length && !of.some((l) => l.tied)) return null;
  return (
    <>
      {begins.map((l) => (
        <span key={`start:${l.id}`} className={css.start} style={{ left: timeToX(l.start - start, ppf) }} data-tie={l.startsOn!.moment} data-lost={lost(l.startsOn!.moment) || undefined} aria-hidden />
      ))}
      <TiedKeys of={of.flatMap((l) => l.tied ?? [])} start={start - by} ppf={ppf} />
    </>
  );
}

/** Keys that hang on a moment, at the foot of what they are on. */
export function TiedKeys({ of, start, ppf }: { of: readonly Hangs[] | undefined; start: Frames; ppf: number }) {
  const lost = useLost();
  return of?.map((t) => <span key={`${t.moment}:${t.at}`} className={css.key} style={{ left: timeToX(t.at - start, ppf) }} data-tie={t.moment} data-lost={lost(t.moment) || undefined} aria-hidden />);
}

function useLost(): (id: string) => boolean {
  const moments = useEditor((s) => s.project?.sequence.moments);
  return (id) => isLost(moments ? { moments } : {}, id);
}

/** For those who hear the timeline. */
export const tiedTo = (layers: readonly Layer[]): string => {
  const on = [...new Set(layers.flatMap(momentsOn))];
  return on.length ? `, tied to ${on.join(" and ")}` : "";
};
