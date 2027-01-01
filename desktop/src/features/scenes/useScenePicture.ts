import { useEffect, useState } from "react";
import type { TomadaClient } from "../../adapter/client";
import type { FilmScene, Id } from "../../domain/types";
import { filmOf } from "../../domain/versions";
import { useEditor } from "../../state/store";

/** The pictures of scenes by what is in them, and the last one of each scene: it stands until the new one is drawn. */
const drawn = new Map<string, string>();
const last = new Map<string, string>();
const KEPT = 400;
/** One at a time: a film can have two hundred, and somebody may be waiting for something else from that engine. */
let turn: Promise<unknown> = Promise.resolve();
/** An edit in a scene is seldom the last: its picture is drawn once it has stood for a moment. */
const STANDS_MS = 700;

function ask(client: TomadaClient, project: Id, scene: Id, stamp: string, signal: AbortSignal): Promise<string | null> {
  const next = turn.then(() => (signal.aborted ? null : (drawn.get(stamp) ?? client.scenePicture!(project, scene, stamp, signal).catch(() => null))));
  turn = next;
  return next;
}

/** A picture of a scene for its block and the list: the one it came with, or one drawn by the engine. */
export function useScenePicture({ id, picture, stamp, runs }: FilmScene): string | undefined {
  const client = useEditor((s) => s.client);
  const project = useEditor((s) => (s.project ? filmOf(s.project.id) : undefined));
  const [, redraw] = useState(0);
  const wanted = !picture && !!stamp && runs > 0 && !!project && !!client.scenePicture && !drawn.has(stamp);
  useEffect(() => {
    if (!wanted) return undefined;
    const stop = new AbortController();
    const timer = setTimeout(
      () =>
        void ask(client, project!, id, stamp!, stop.signal).then((url) => {
          if (!url || stop.signal.aborted) return;
          drawn.set(stamp!, url);
          last.set(`${project}/${id}`, url);
          for (const k of drawn.keys()) if (drawn.size > KEPT) drawn.delete(k);
          redraw((n) => n + 1);
        }),
      last.has(`${project}/${id}`) ? STANDS_MS : 0,
    );
    return () => {
      clearTimeout(timer);
      stop.abort();
    };
  }, [wanted, client, project, id, stamp]);
  return picture ?? (stamp === undefined ? undefined : drawn.get(stamp)) ?? last.get(`${project}/${id}`);
}
