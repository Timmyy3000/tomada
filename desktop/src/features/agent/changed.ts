import { useCallback, useEffect } from "react";
import { within } from "../../domain/layers";
import type { AgentActivity, Id, Sequence } from "../../domain/types";
import { useEditorApi } from "../../state/store";

/*
 * What the agent changed, shown on the timeline once its turn is over: the clips, words and graphics glow for a moment.
 * It is drawn over the timeline and nothing there is drawn again for it. Whatever a person does there ends it.
 */

/** The film as each turn found it, and what was different after it. */
const turns = new Map<Id, { from: Sequence; ids?: Set<Id> }>();
/** An edit's last refresh can come a little after the turn's end. */
const SETTLE_MS = 400;
const GLOW_MS = 900;
/** More than this at once shows nothing any more. */
const MOST = 60;

/** The clips and layers of `now` that are new or not as they were. */
export function changedIn(from: Sequence, now: Sequence): Set<Id> {
  const ids = new Set<Id>();
  const look = (was: readonly { id: Id }[] = [], is: readonly { id: Id }[] = []) => {
    const before = new Map(was.map((x) => [x.id, x]));
    for (const x of is) {
      const old = before.get(x.id);
      if (old !== x && (!old || JSON.stringify(old) !== JSON.stringify(x))) ids.add(x.id);
    }
  };
  look(from.clips, now.clips);
  look(from.layers, now.layers);
  // Set on a group of the project itself, its keys for one: everything in it moves with that.
  const groups = new Map((from.layerGroups ?? []).map((g) => [g.path, JSON.stringify(g)]));
  const paths = (now.layerGroups ?? []).filter((g) => groups.get(g.path) !== JSON.stringify(g)).map((g) => g.path);
  const still = new Set((now.layerGroups ?? []).map((g) => g.path));
  paths.push(...[...groups.keys()].filter((path) => !still.has(path)));
  for (const l of now.layers ?? []) if (paths.some((path) => within(l.group, path))) ids.add(l.id);
  return ids;
}

let end = () => {};
/** Let what is on screen of `ids` glow once, unless the person is doing something there. */
export function glow(ids: ReadonlySet<Id>): void {
  end();
  const scroller = document.querySelector<HTMLElement>("[data-timeline-scroller]");
  if (!scroller || !ids.size || document.querySelector(":active")) return;
  const area = scroller.getBoundingClientRect();
  const left = scroller.querySelector("[data-head]")?.getBoundingClientRect().right ?? area.left;
  const over = document.createElement("div");
  over.dataset.agentGlow = "";
  over.ariaHidden = "true";
  over.style.cssText = `position:fixed;z-index:5;overflow:hidden;pointer-events:none;left:${left}px;top:${area.top}px;width:${area.right - left}px;height:${area.height}px`;
  const things = [...scroller.querySelectorAll<HTMLElement>("[data-clip-id], [data-layers]")].filter((el) => (el.dataset.clipId ?? el.dataset.layers!).split(" ").some((id) => ids.has(id)));
  for (const el of things.slice(0, MOST)) {
    const r = el.getBoundingClientRect();
    if (r.right < left || r.left > area.right || r.bottom < area.top || r.top > area.bottom) continue;
    const mark = document.createElement("div");
    mark.style.cssText = `position:absolute;left:${r.left - left}px;top:${r.top - area.top}px;width:${r.width}px;height:${r.height}px;border-radius:6px;background:color-mix(in srgb, var(--color-accent) 20%, transparent);box-shadow:inset 0 0 0 1.5px var(--color-accent)`;
    over.append(mark);
  }
  if (!over.childElementCount) return;
  document.body.append(over);
  over.animate?.([{ opacity: 0 }, { opacity: 1, offset: 0.18 }, { opacity: 1, offset: 0.4 }, { opacity: 0 }], { duration: GLOW_MS, easing: "ease", fill: "forwards" });
  const events = ["pointerdown", "wheel", "keydown", "resize", "scroll"] as const;
  const timer = setTimeout(() => end(), GLOW_MS);
  end = () => {
    clearTimeout(timer);
    over.remove();
    for (const e of events) window.removeEventListener(e, end, true);
    end = () => {};
  };
  for (const e of events) window.addEventListener(e, end, { capture: true, passive: true });
}

/** Watches a turn: shows what it changed when it ends. Gives what shows it again. */
export function useChanged(turn: Id, { status, edits }: AgentActivity): () => void {
  const api = useEditorApi();
  useEffect(() => {
    const now = () => api.getState().project?.sequence;
    if (status === "working") {
      const seq = now();
      if (edits === 0 && seq) turns.set(turn, { from: seq });
      return;
    }
    const found = turns.get(turn);
    if (!found || found.ids || !edits) return;
    const timer = setTimeout(() => {
      const seq = now();
      if (!seq) return;
      found.ids = changedIn(found.from, seq);
      if (!api.getState().playing) glow(found.ids);
    }, SETTLE_MS);
    return () => clearTimeout(timer);
  }, [api, turn, status, edits]);
  return useCallback(() => {
    const ids = turns.get(turn)?.ids;
    if (ids && !api.getState().playing) glow(ids);
  }, [api, turn]);
}
