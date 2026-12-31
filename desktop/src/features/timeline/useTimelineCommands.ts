import { useCallback, useEffect, useRef, type RefObject, type Dispatch, type SetStateAction } from "react";
import { pairPlan } from "../../domain/pairs";
import { partNamed } from "../../domain/parts";
import { sceneOf } from "../../domain/versions";
import type { StoreApi } from "zustand";
import { timelineCommands, type TimelineCommand } from "./commands";
import type { EditOp } from "../../domain/edits";
import { formatCompact } from "../../domain/time";
import type { Frames } from "../../domain/types";
import type { EditorStore } from "../../state/store";
import { moveDelta, moveLabel, planMove, ripplePlan, splitPlan, type DragContext, type RippleKind } from "./editMath";
import { shiftBy } from "../../domain/layerEdits";
import { barsFor, groupsOf } from "../../domain/layers";
import { namesOf, who } from "./names";
import { chosenClips, groupChosen, movePart, removePart, takeApart } from "./partEdits";
import { close } from "./PartsRow";
import type { Span } from "./useRulerDrag";

export const isTyping = (el: EventTarget | null) =>
  el instanceof HTMLElement && (el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName));

/** The timeline's edits by key, menu and toolbar, and its keys. The callbacks are stable. */
export function useTimelineCommands(
  api: StoreApi<EditorStore>,
  rootRef: RefObject<HTMLElement | null>,
  /** What is on the timeline now, for snapping. */
  ctx: () => DragContext,
  range: Span | null,
  setRange: Dispatch<SetStateAction<Span | null>>,
) {
  const split = useCallback(async () => {
    const s = api.getState();
    if (!s.project) return;
    const plan = splitPlan(s.project.sequence, chosenClips(s), s.frame);
    if (plan.ids.length === 0) return s.notify(plan.reason ?? "Nothing to split.");
    const skipped = plan.skipped.length ? ` · skipped locked ${plan.skipped.map((t) => t.ref).join(" and ")}` : "";
    await s.edit(
      { type: "split", clipIds: plan.ids, at: s.frame },
      `Split ${who(namesOf(s.project, plan.ids))} at ${formatCompact(s.frame, s.project.sequence.fps)}${skipped}`,
      `Split ${who(namesOf(s.project, plan.ids))}`,
    );
  }, [api]);

  /** Ctrl+Shift+K: every clip under the playhead on an unlocked track, whatever is selected. */
  const splitAll = useCallback(async () => {
    const s = api.getState();
    if (!s.project) return;
    const plan = splitPlan(s.project.sequence, [], s.frame);
    if (plan.ids.length === 0) return s.notify(plan.reason ?? "Nothing to split.");
    await s.edit({ type: "split", clipIds: plan.ids, at: s.frame }, `Split ${who(namesOf(s.project, plan.ids))} at ${formatCompact(s.frame, s.project.sequence.fps)}`, `Split ${who(namesOf(s.project, plan.ids))}`);
  }, [api]);

  /**
   * Q / W / Shift+Delete (13E): one undoable batch, then the playhead parks at the join. One at a time: a second
   * ripple planned while the first is in flight would be planned from the state before it, and over-trim or
   * over-shift once both land.
   */
  const rippling = useRef(false);
  const ripple = useCallback(
    async (kind: RippleKind) => {
      const s = api.getState();
      if (!s.project || rippling.current) return;
      if (kind === "delete" && s.selectedPart) return s.notify("A group can be deleted, but its gap stays. Press Delete, then move what follows.");
      const plan = ripplePlan(s.project.sequence, kind, s.frame, chosenClips(s), s.project.media);
      if (!plan.ok) return s.notify(plan.reason);
      const names = who(namesOf(s.project, plan.ids));
      const [done, doing] =
        kind === "start" ? [`Trimmed the start of ${names} to the playhead`, `Trim start of ${names}`] : kind === "end" ? [`Trimmed the end of ${names} to the playhead`, `Trim end of ${names}`] : [`Deleted ${names} and closed the gap`, `Delete ${names}, close the gap`];
      rippling.current = true;
      try {
        if (!(await s.edit(plan.op, done, doing))) return;
      } finally {
        rippling.current = false;
      }
      s.seek(plan.join);
      if (kind === "delete") s.selectClips([]);
    },
    [api],
  );

  /** Ctrl+L: a clip and its sound apart, or a picture and a sound together. */
  const pair = useCallback(async () => {
    const s = api.getState();
    if (!s.project) return;
    const plan = pairPlan(s.project.sequence, s.selectedClipIds);
    if (!plan) return s.notify("Select a clip with its sound to separate them, or a picture and a sound to link them.");
    const name = who(namesOf(s.project, plan.ids));
    const did = plan.linked ? await s.edit(plan.op, `Linked ${name}`, `Link ${name}`) : await s.edit(plan.op, `Separated ${name} from its sound`, `Separate ${name} from its sound`);
    // Apart, a click takes one of them: so is the selection now.
    if (did && !plan.linked) s.selectClips([plan.ids[0]!]);
  }, [api]);

  /** Ctrl+G and Ctrl+Shift+G: a part of the film that goes as one, or no more. */
  const group = useCallback(() => groupChosen(api), [api]);
  const ungroup = useCallback(() => takeApart(api), [api]);

  // 10D: a finished clip volume drag. Stable, so clips don't render again for it.
  const onGain = useCallback((op: EditOp, label: string) => void api.getState().edit(op, label), [api]);
  const remove = useCallback(async () => {
    const s = api.getState();
    if (!s.project) return;
    const part = partNamed(s.project.sequence, s.selectedPart);
    if (part) return removePart(api, part);
    // A selected caption (one selection at a time): Delete removes it and leaves a gap, unless its track is locked.
    const track = s.project.sequence.captions;
    const cue = s.selectedCueId ? track?.cues.find((c) => c.id === s.selectedCueId) : undefined;
    if (cue && !track!.locked) {
      const when = formatCompact(cue.start, s.project.sequence.fps);
      if (await s.edit({ type: "removeCue", cueId: cue.id }, `Deleted the caption at ${when}`, "Delete caption")) s.selectCue(null);
      return;
    }
    const layers = (s.project.sequence.layers ?? []).filter((l) => s.selectedLayerIds.includes(l.id) && !l.locked);
    if (layers.length) {
      const bar = barsFor(groupsOf(s.project.sequence.layers!, s.project.sequence.fps), s.selectedLayerIds, s.selectedLayerBar)?.at(-1);
      const name = bar?.label ?? `${layers.length} layers`;
      // A group with a locked layer in it can't go as one: what isn't locked does.
      const group = layers.length === bar?.layers.length ? bar.group : undefined;
      await s.edit({ type: "removeLayers", ids: layers.map((l) => l.id), group }, `Deleted ${name}`, `Delete ${name}`);
      return;
    }
    if (s.selectedClipIds.length === 0) return;
    const locked = new Set(s.project.sequence.tracks.filter((t) => t.locked).map((t) => t.id));
    const ids = s.project.sequence.clips.filter((c) => s.selectedClipIds.includes(c.id) && !locked.has(c.trackId)).map((c) => c.id);
    if (ids.length === 0) return;
    await s.edit({ type: "delete", clipIds: ids }, `Deleted ${who(namesOf(s.project, ids))}`, `Delete ${who(namesOf(s.project, ids))}`);
    s.selectClips([]);
  }, [api]);

  const nudge = useCallback(
    async (dir: number) => {
      const s = api.getState();
      const part = s.project && partNamed(s.project.sequence, s.selectedPart);
      if (part) return movePart(api, part, dir);
      const bar = s.selectedLayerIds.length ? barsFor(groupsOf(s.project?.sequence.layers ?? [], s.project?.sequence.fps ?? 30), s.selectedLayerIds, s.selectedLayerBar)?.at(-1) : undefined;
      if (bar && !bar.layers.some((l) => l.locked)) {
        const by = shiftBy(bar, dir);
        if (by) await s.edit({ type: "layers", ids: s.selectedLayerIds, group: bar.group, act: { do: "shift", by } }, moveLabel([bar.label], by, s.project!.sequence.fps), `Move ${bar.label}`);
        return;
      }
      if (!s.project || s.selectedClipIds.length === 0) return;
      // Frame nudges ignore snapping.
      const { delta } = moveDelta({ ...ctx(), snapping: false }, s.selectedClipIds, dir);
      if (delta === 0) return;
      // One clip or linked pair nudged into a neighbour goes to a free row like any move; a wider selection is refused.
      const plan = planMove(s.project.sequence, s.selectedClipIds, delta, undefined, s.project.media);
      if (!plan.ok) return s.notify(plan.reason);
      const first = Object.values(plan.tracks)[0];
      const to = first ? plan.placement.tracks.find((t) => t.id === first) : undefined;
      await s.edit(plan.op, moveLabel(namesOf(s.project, s.selectedClipIds), delta, s.project.sequence.fps, to), `Move ${who(namesOf(s.project, s.selectedClipIds))}`);
    },
    [api],
  );

  // Timeline keys (decision 0045: Premiere's, CapCut's only where Premiere leaves a key free) work when focus is in
  // the timeline or nowhere in particular. Ctrl+Z/Y are the shell's; J/K/L, F and the Source's I/O are the viewer's.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isTyping(e.target) || e.defaultPrevented || api.getState().picking) return;
      const active = document.activeElement;
      const inside = !!active && !!rootRef.current?.contains(active);
      if (!inside && active && active !== document.body) return;
      const s = api.getState();
      const k = e.key.toLowerCase();
      const arrow = e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0;
      // A held edit key acts once; arrows (step, nudge) and zoom repeat on purpose. Keys this handler doesn't
      // act on (Tab, ArrowUp/Down, PageUp/Down, Home/End) are never touched, so they repeat as usual.
      const repeatable = arrow !== 0 || e.key === "=" || e.key === "+" || e.key === "-";
      const run = (f: () => unknown) => {
        e.preventDefault();
        if (e.repeat && !repeatable) return;
        void f();
      };
      if (e.ctrlKey || e.metaKey) {
        if (e.altKey) {
          // AltGr is Ctrl and Alt on many keyboards: there it types a letter, and this is none.
          if (k === "g" && !e.shiftKey && !e.getModifierState?.("AltGraph") && !s.unsupported("makeScene")) run(() => s.makeScene());
          return;
        }
        if (k === "k" || k === "b") run(e.shiftKey ? splitAll : split);
        else if (k === "l" && !e.shiftKey) run(pair);
        else if (k === "g") run(e.shiftKey ? ungroup : group);
        else if (k === "a" && !e.shiftKey) run(() => s.project && s.selectClips(s.project.sequence.clips.map((c) => c.id)));
        else if (e.key === "=" || e.key === "+") run(() => s.setZoom(s.zoom * 2));
        else if (e.key === "-") run(() => s.setZoom(s.zoom / 2));
        return;
      }
      if (e.altKey) {
        if (arrow) run(() => nudge(arrow * (e.shiftKey ? 5 : 1)));
        else if (e.key === "Backspace" && !e.shiftKey) run(() => ripple("delete"));
        else if (e.key === "ArrowUp" && !e.shiftKey && s.project && sceneOf(s.project.id) !== null) run(() => s.openScene(null));
        return;
      }
      if (e.key === "Delete" || e.key === "Backspace") run(e.shiftKey && e.key === "Delete" ? () => ripple("delete") : remove);
      else if (e.shiftKey) {
        if (k === "z") run(() => s.setZoom(1));
      } else if (k === "q" || k === "w") run(() => ripple(k === "q" ? "start" : "end"));
      else if (k === "v" || k === "c") run(() => s.setTool(k === "v" ? "select" : "razor"));
      else if (k === "s") run(() => s.toggleSnapping());
      else if (e.key === "=" || e.key === "+") run(() => s.setZoom(s.zoom * 2));
      else if (e.key === "-") run(() => s.setZoom(s.zoom / 2));
      else if (e.key === "\\") run(() => s.setZoom(1));
      else if (arrow) run(() => s.step(arrow));
      else if ((k === "i" || k === "o") && s.playTarget === "timeline") run(() => mark(k === "i" ? "in" : "out", s.frame));
      else if (e.key === "Escape" && s.openedPart) run(() => close(api, s.openedPart!));
      else if (inside && e.key === "Escape" && range) setRange(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [api, split, splitAll, remove, nudge, ripple, range, pair, group, ungroup]);

  useEffect(() => {
    Object.assign(timelineCommands, { split, splitAll, trimStart: () => ripple("start"), trimEnd: () => ripple("end"), rippleDelete: () => ripple("delete"), delete: remove, pair, group, ungroup });
    return () => {
      for (const k of Object.keys(timelineCommands)) delete timelineCommands[k as TimelineCommand];
    };
  }, [split, splitAll, ripple, remove, pair, group, ungroup]);

  /** I / O on the timeline: set the marked range's start or end at the playhead, keeping the other end. */
  const mark = (edge: "in" | "out", at: Frames) =>
    setRange((r) => {
      const start = edge === "in" ? at : (r?.start ?? 0);
      const end = edge === "out" ? at : Math.max(r?.end ?? 0, at + 1);
      return end > start ? { start, end } : edge === "in" ? { start, end: start + 1 } : null;
    });

  return { onGain };
}
