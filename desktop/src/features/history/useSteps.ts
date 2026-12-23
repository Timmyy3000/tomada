import { useCallback, useEffect, useRef, useState } from "react";
import type { HistoryRow } from "../../domain/history";
import type { Sequence } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";

interface Known {
  project: string;
  /** The film they were read for: with another one on screen, its newest steps may be missing. */
  film: Sequence | undefined;
  /** The newest first, without a gap. */
  rows: HistoryRow[];
  /** What to ask for the ones before them. */
  next: number | undefined;
}

const same = (a: HistoryRow, b: HistoryRow) => a.id === b.id && a.at === b.at && a.parent === b.parent && a.label === b.label;

/**
 * The open project's steps, the newest first, read while `shown`: the newest again with every change of the film, and
 * older ones when asked. The engine only ever adds steps, so what is known stays; another file at the same place is
 * read from the start. `film` is the one the rows go up to: until it is the one on screen, they are being read.
 */
export function useSteps(shown: boolean): { rows: HistoryRow[] | null; film: Sequence | undefined; more: (() => void) | null; failed: boolean; again: () => void } {
  const api = useEditorApi();
  const project = useEditor((s) => s.project?.id);
  const film = useEditor((s) => s.project?.sequence);
  const [known, setKnown] = useState<Known | null>(null);
  const [failed, setFailed] = useState(false);
  const [tries, setTries] = useState(0);
  const latest = useRef(known);
  latest.current = known;
  /** One read at a time, in the order asked. */
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const mine = known && known.project === project ? known : null;

  useEffect(() => {
    if (!shown || !project) return undefined;
    let stopped = false;
    const newest = async () => {
      const { client } = api.getState();
      if (stopped || !client.historyPage) return;
      const old = latest.current?.project === project ? latest.current : null;
      const fresh: HistoryRow[] = [];
      let before: number | undefined;
      let now: Known | null = null;
      while (!now) {
        const page = await client.historyPage(project, before);
        if (stopped) return;
        const top = old?.rows[0];
        const i = top ? page.rows.findIndex((r) => r.id === top.id) : -1;
        if (i >= 0 && same(page.rows[i]!, top!)) now = { project, film, rows: [...fresh, ...page.rows.slice(0, i), ...old!.rows], next: old!.next };
        else {
          fresh.push(...page.rows);
          // Nothing known yet, or it isn't of this file: the newest are enough to begin with.
          if (!top || i >= 0 || page.next === undefined || fresh.at(-1)!.id < top.id) now = { project, film, rows: fresh, next: page.next };
          before = page.next;
        }
      }
      latest.current = now;
      setKnown(now);
      setFailed(false);
    };
    queue.current = queue.current.then(newest).catch(() => !stopped && setFailed(true));
    return () => {
      stopped = true;
    };
  }, [api, shown, project, film, tries]);

  const asked = useRef(false);
  const older = useCallback(() => {
    if (asked.current) return;
    asked.current = true;
    queue.current = queue.current
      .then(async () => {
        const old = latest.current;
        const { client, project: open } = api.getState();
        if (!old || old.next === undefined || open?.id !== old.project) return;
        const page = await client.historyPage!(old.project, old.next);
        const now = { ...old, rows: [...old.rows, ...page.rows], next: page.next };
        latest.current = now;
        setKnown(now);
      })
      .catch(() => setFailed(true))
      .finally(() => (asked.current = false));
  }, [api]);

  return { rows: mine?.rows ?? null, film: mine?.film, more: failed || mine?.next === undefined ? null : older, failed, again: useCallback(() => setTries((n) => n + 1), []) };
}
