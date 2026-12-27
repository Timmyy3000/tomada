import { memo } from "react";
import type { Layer } from "../../domain/layers";
import { isLost, momentSays, momentsOn, type Hangs, type Moment } from "../../domain/moments";
import type { Frames, Id } from "../../domain/types";
import { useEditor } from "../../state/store";
import { clock } from "./names";
import { timeToX } from "./timelineMath";
import css from "./Moments.module.css";

/** Room a name gets at most, and the least it is written in. */
const MOST = 120;
const LEAST = 22;
/** About how wide a name is. ponytail: guessed from its letters, so that nothing is measured while the timeline scrolls. */
const wide = (name: string) => Math.min(MOST, Math.ceil([...name].length * 7.2) + 17);

export interface MomentPlace {
  moment: Moment;
  x: number;
  /** 0: only its mark. */
  width: number;
}

/**
 * Where each name goes on the ruler: up to the next one, and only its mark where that leaves no room. The ruler's times
 * are one `every` px and `label` px wide: a name lies over one of them at most, and never over two in a row.
 */
export function momentPlaces(moments: readonly Moment[], ppf: number, every = Infinity, label = 0): MomentPlace[] {
  let hidden = -2;
  return moments.map((moment, i) => {
    const x = timeToX(moment.at, ppf);
    const next = moments.slice(i + 1).find((m) => m.at > moment.at);
    // The first time that it can lie over, and where the one after that begins.
    const over = Number.isFinite(every) ? Math.max(0, Math.floor((x - label) / every) + 1) : Infinity;
    const room = Math.min(next ? timeToX(next.at, ppf) - x - 3 : Infinity, over === Infinity ? Infinity : (over + 1) * every - x - 2);
    // Two at one time: the last has the name's place, and says both.
    const width = moments[i + 1]?.at === moment.at ? 0 : Math.min(wide(moment.id), room);
    const covers = over !== Infinity && over * every < x + width + 2;
    if (width < LEAST || (covers && over === hidden + 1)) return { moment, x, width: 0 };
    if (covers) hidden = over;
    return { moment, x, width };
  });
}

/** Whether a name lies over this place of the ruler. */
export const covered = (places: readonly MomentPlace[], x: number, label: number): boolean => places.some((p) => p.width > 0 && x < p.x + p.width + 2 && x + label > p.x);

/** The names of times, on the ruler, which goes to the time when one is pressed. */
export function MomentMarks({ places, fps, x0, x1 }: { places: readonly MomentPlace[]; fps: number; x0: number; x1: number }) {
  return places
    .filter((p) => p.x + MOST >= x0 && p.x <= x1)
    .map(({ moment, x, width }) => {
      const here = places.filter((p) => p.moment.at === moment.at).map((p) => p.moment);
      return (
        <span key={moment.id} className={css.moment} style={{ left: x }} data-moment={moment.id} data-at={moment.at} data-lost={here.some((m) => m.lost) || undefined} title={`${here.map(momentSays).join("\n")}\n${clock(moment.at, fps)}${here.some((m) => !m.follows) ? "\nDrag to move it, with what is tied to it." : ""}`}>
          {width > 0 && (
            <span className={css.name} style={{ maxWidth: width }}>
              {here.map((m) => m.id).join(", ")}
            </span>
          )}
        </span>
      );
    });
}

/** The ruler's names for those who hear the timeline. */
export const MomentList = memo(function MomentList({ moments, fps }: { moments: readonly Moment[]; fps: number }) {
  return (
    <ul className="visually-hidden" aria-label="Moments">
      {moments.map((m) => (
        <li key={m.id}>{`${clock(m.at, fps)}, ${momentSays(m)}`}</li>
      ))}
    </ul>
  );
});

/** Each once: several layers of one bar can hang on a moment alike. */
const once = (of: readonly Hangs[]): Hangs[] => [...new Map(of.map((t) => [`${t.moment}:${t.at}`, t])).values()];

/** What of these layers hangs on a moment: a line where one starts or ends on it, and its keys. */
export function Ties({ of, start, by, ppf }: { of: readonly Layer[]; start: Frames; by: Frames; ppf: number }) {
  const lost = useLost();
  const begins = once(of.flatMap((l) => (l.startsOn ? [{ at: l.start, moment: l.startsOn.moment }] : [])));
  const ends = once(of.flatMap((l) => (l.endsOn ? [{ at: l.end, moment: l.endsOn.moment }] : [])));
  return (
    <>
      {begins.map((t) => (
        <span key={`${t.moment}:${t.at}`} className={css.start} style={{ left: timeToX(t.at - start, ppf) }} data-tie={t.moment} data-lost={lost(t.moment) || undefined} aria-hidden />
      ))}
      {ends.map((t) => (
        <span key={`end:${t.moment}:${t.at}`} className={`${css.start} ${css.end}`} style={{ left: timeToX(t.at - start, ppf) }} data-tie={t.moment} data-tie-end data-lost={lost(t.moment) || undefined} aria-hidden />
      ))}
      <TiedKeys of={of.flatMap((l) => l.tied ?? [])} start={start - by} ppf={ppf} />
    </>
  );
}

/** Keys that hang on a moment, at the foot of what they are on. */
export function TiedKeys({ of, start, ppf }: { of: readonly Hangs[] | undefined; start: Frames; ppf: number }) {
  const lost = useLost();
  return of && once(of).map((t) => <span key={`${t.moment}:${t.at}`} className={css.key} style={{ left: timeToX(t.at - start, ppf) }} data-tie={t.moment} data-lost={lost(t.moment) || undefined} aria-hidden />);
}

export function useLost(): (id: Id) => boolean {
  const moments = useEditor((s) => s.project?.sequence.moments);
  return (id) => isLost(moments ? { moments } : {}, id);
}

/** For those who hear the timeline. */
export const tiedTo = (layers: readonly Layer[], group: readonly Hangs[] | undefined, lost: (id: Id) => boolean): string => {
  const on = [...new Set([...layers.flatMap(momentsOn), ...(group ?? []).map((t) => t.moment)])];
  return on.length ? `, tied to ${on.map((id) => (lost(id) ? `${id}, which is lost` : id)).join(" and ")}` : "";
};
