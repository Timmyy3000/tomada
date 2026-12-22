import { useEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { clipEnd } from "../../domain/edits";
import { barNow, layersAfter, placeOf, type LayerAct } from "../../domain/layerEdits";
import { barsFor, groupsOf, pathTo, type Layer } from "../../domain/layers";
import { placedAt } from "../../domain/properties";
import type { Frames, Id, Project } from "../../domain/types";
import { useEditor, useEditorApi, type EditorState } from "../../state/store";
import { track } from "../timeline/track";
import { LayerBoxes, type Box } from "./layerBoxes";
import styles from "./Viewer.module.css";

/** At most this many of a selection are measured for its box, which grows as they come: each takes the engine a sixth of a second. */
const MEASURED = 60;
/** A layer covering this much of the frame is taken for a backdrop. */
const WHOLE = 0.8;

const union = (boxes: Box[]): Box | null =>
  boxes.length ? { x0: Math.min(...boxes.map((b) => b.x0)), y0: Math.min(...boxes.map((b) => b.y0)), x1: Math.max(...boxes.map((b) => b.x1)), y1: Math.max(...boxes.map((b) => b.y1)) } : null;

/** Whether a clip drawn over `l` hides it at a point of the frame: an upright, solid picture with nothing that lets it show through. */
function behindFootage(project: Project, l: Layer, at: { x: number; y: number }, frame: Frames): boolean {
  if (l.belowTrack === undefined) return false;
  const { sequence: seq, media } = project;
  const over = new Set(seq.tracks.filter((t) => !t.hidden && Number(/^V(\d+)$/.exec(t.ref)?.[1] ?? 0) > l.belowTrack!).map((t) => t.id));
  return seq.clips.some((c) => {
    if (!over.has(c.trackId) || frame < c.start || frame >= clipEnd(c) || c.text || c.seeThrough) return false;
    const p = placedAt(seq.frame, c, media.find((m) => m.id === c.assetId), frame);
    if (p.rotation !== 0 || p.opacity < 1) return false;
    // Scaled about its middle.
    const [w, h] = [p.width * p.scale, p.height * p.scale];
    const [x, y] = [p.left + (p.width - w) / 2, p.top + (p.height - h) / 2];
    return at.x >= x && at.x <= x + w && at.y >= y && at.y <= y + h;
  });
}

const CORNERS = ["nw", "ne", "sw", "se"] as const;
/** The box and the change as the pointer has gone by dx, dy canvas px from a press on it: moved, or by a corner bigger or smaller about the opposite one. */
export function dragged(box: Box, corner: (typeof CORNERS)[number] | undefined, dx: number, dy: number): { box: Box; move?: [number, number]; grow?: [number, { x: number; y: number }] } {
  if (!corner) {
    const [x, y] = [Math.round(dx), Math.round(dy)];
    return { box: { x0: box.x0 + x, y0: box.y0 + y, x1: box.x1 + x, y1: box.y1 + y }, move: [x, y] };
  }
  const [w, h] = [box.x1 - box.x0, box.y1 - box.y0];
  const [right, down] = [corner[1] === "e" ? 1 : -1, corner[0] === "s" ? 1 : -1];
  const about = { x: right > 0 ? box.x0 : box.x1, y: down > 0 ? box.y0 : box.y1 };
  // Along the diagonal, as a picture keeps its shape; never to nothing.
  const by = Math.max(0.05, 1 + (dx * right * w + dy * down * h) / (w * w + h * h));
  const at = (v: number, o: number) => o + (v - o) * by;
  return { box: { x0: at(box.x0, about.x), y0: at(box.y0, about.y), x1: at(box.x1, about.x), y1: at(box.y1, about.y) }, grow: [by, about] };
}

/** What is selected, whatever it is: another value once anyone has selected anything since. */
const selection = (s: EditorState) => [s.selectedLayerIds, s.selectedClipIds, s.selectedCueId, s.selectedCut, s.selectedTransitionId, s.selectedAssetId];

/**
 * Over the paused picture: a click selects the text or graphic under it, and what is selected has a box around it, with
 * a dashed one round the group it is part of. Dragging the box moves it and a corner resizes it: the box goes with the
 * hand, and the picture is drawn anew when it is let go. The engine says where each layer's ink is in this frame (layerBoxes.ts).
 */
export function LayerPicker({ project, frame }: { project: Project; frame: Frames }) {
  const api = useEditorApi();
  const client = useEditor((s) => s.client);
  const picking = useEditor((s) => s.picking !== null);
  const selected = useEditor((s) => s.selectedLayerIds);
  const seq = project.sequence;
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  // Topmost first: drawing order, with those under a video track after all the others.
  const here = useMemo(
    () => [...(seq.layers ?? [])].filter((l) => !l.hidden && l.start <= frame && frame < l.end).reverse().sort((a, b) => (b.belowTrack ?? Infinity) - (a.belowTrack ?? Infinity) || 0),
    [seq.layers, frame],
  );
  const boxes = useMemo(() => new LayerBoxes(async (id, at) => new Map([[id, (await client.layerBox?.(project.id, id, at)) ?? null]])), [client, project.id]);
  boxes.at(frame, seq.layers);

  const [box, setBox] = useState<Box | null>(null);
  const [around, setAround] = useState<Box | null>(null);
  const path = useMemo(() => barsFor(groups, selected), [groups, selected]);
  // The words of its line, or the parts of its label; a group is outlined itself.
  const parent = path && path.length > 1 && !path.at(-1)!.items ? path.at(-2)! : null;
  const shown = here.filter((l) => selected.includes(l.id)).map((l) => l.id);
  const rest = parent ? here.filter((l) => parent.layers.includes(l)).map((l) => l.id) : [];
  const key = `${shown.join("|")}/${rest.join("|")}`;
  // Where the hand has put it: shown until the engine says where it is after the edit.
  const [held, setHeld] = useState<Box | null>(null);
  const holding = useRef(false);
  /** Changes let go and not saved yet, and the layers as they will be with them: another drag goes on from there. */
  const waiting = useRef(0);
  const ahead = useRef<Layer[] | null>(null);
  const [settled, setSettled] = useState(0);
  // The box of a few of its layers is another box: a corner of that isn't one to pull.
  const [whole, setWhole] = useState(false);
  useEffect(() => {
    let live = true;
    setBox(null);
    setWhole(false);
    setAround(null);
    void (async () => {
      const got: Box[] = [];
      for (const id of shown.slice(0, MEASURED)) {
        const b = await boxes.box(id);
        if (!live || b === undefined) return;
        if (!b) continue;
        got.push(b);
        setBox(union(got));
      }
      setWhole(shown.length <= MEASURED);
      if (!holding.current && !waiting.current) setHeld(null);
      if (rest.length < 2 || rest.length > MEASURED) return;
      const all = await Promise.all(rest.map((id) => boxes.box(id)));
      if (live && !all.includes(undefined)) setAround(union(all.filter((b) => !!b)));
    })();
    return () => {
      live = false;
    };
  }, [boxes, key, frame, seq.layers, settled]); // eslint-disable-line react-hooks/exhaustive-deps

  // With the pointer over the picture a click is likely: measure ahead, so it is answered from what is known.
  const [over, setOver] = useState(false);
  useEffect(() => {
    if (!over || picking) return;
    const timer = setTimeout(() => here.forEach((l) => void boxes.box(l.id)), 300);
    return () => clearTimeout(timer);
  }, [over, picking, here, boxes]);

  const clicks = useRef(0);
  const pick = async (x: number, y: number) => {
    const mine = ++clicks.current;
    // At once: finding what is under the pointer can take a moment.
    api.getState().selectLayers([]);
    const then = selection(api.getState());
    const select = (id: Id) => {
      // A thing drawn in steps is picked whole; else the word or drawing itself. What it is in opens.
      const at = pathTo(groups, id);
      const to = at.findIndex((b) => b.steps);
      const bar = to < 0 ? at.at(-1)! : at[to]!;
      const s = api.getState();
      for (const g of at.slice(0, at.indexOf(bar))) if (!s.openLayerGroups.includes(g.key)) s.toggleLayerGroup(g.key);
      s.selectLayers(bar.layers.map((l) => l.id));
    };
    // A shade or vignette over the whole picture is on top of everything: it is meant only where nothing else is.
    let whole: Id | null = null;
    for (const l of here) {
      const b = await boxes.box(l.id, true);
      // Another click, another frame, or something else selected meanwhile.
      if (mine !== clicks.current || b === undefined || selection(api.getState()).some((v, i) => v !== then[i])) return;
      if (!b || x < b.x0 || x > b.x1 || y < b.y0 || y > b.y1 || behindFootage(project, l, { x, y }, frame)) continue;
      if ((b.x1 - b.x0) * (b.y1 - b.y0) < WHOLE * seq.frame.width * seq.frame.height) return select(l.id);
      whole ??= l.id;
    }
    if (whole) select(whole);
  };

  const bar = path?.at(-1);
  const editable = !!bar && !picking && !bar.layers.some((l) => l.locked) && !api.getState().unsupported("layers");
  const press = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || picking) return;
    const r = e.currentTarget.getBoundingClientRect();
    const per = seq.frame.width / r.width;
    const [x, y] = [(e.clientX - r.left) * per, (e.clientY - r.top) * per];
    const [fromX, fromY] = [e.clientX, e.clientY];
    const now = held ?? box;
    const corner = (e.target as HTMLElement).dataset.corner as (typeof CORNERS)[number] | undefined;
    if (!editable || !now || (!corner && (x < now.x0 || x > now.x1 || y < now.y0 || y > now.y1))) return void pick(x, y);
    e.preventDefault();
    if (corner && !whole) return;
    // From where it is with what was let go before, saved or not.
    const from = { layers: ahead.current ?? seq.layers!, fps: seq.fps };
    const ids = bar.layers.map((l) => l.id);
    let to: ReturnType<typeof dragged> | null = null;
    const stop = () => {
      holding.current = false;
      setHeld(waiting.current ? now : null);
    };
    track(
      (ev) => {
        const [dx, dy] = [ev.clientX - fromX, ev.clientY - fromY];
        if (!to && Math.hypot(dx, dy) < 3) return;
        holding.current = true;
        to = dragged(now, corner, dx * per, dy * per);
        setHeld(to.box);
      },
      () => {
        // Not dragged: a click, on what is under it.
        if (!to) return corner ? undefined : void pick(x, y);
        if (to.move ? !to.move[0] && !to.move[1] : to.grow![0] === 1) return stop();
        holding.current = false;
        const at = barNow(from, ids);
        if (!at) return stop();
        const place = placeOf(at);
        // About a point of the thing itself, wherever that is by the time it is saved.
        const act: LayerAct = to.move ? { do: "move", dx: to.move[0], dy: to.move[1] } : { do: "grow", by: to.grow![0], about: { x: to.grow![1].x - place.x, y: to.grow![1].y - place.y } };
        const [done, what] = to.move ? [`Moved ${bar.label}`, `Move ${bar.label}`] : [`Made ${bar.label} ${to.grow![0] < 1 ? "smaller" : "bigger"}`, `Resize ${bar.label}`];
        save(ids, act, done!, what!);
      },
      stop,
    );
  };
  const save = (ids: Id[], act: LayerAct, done: string, what: string) => {
    ahead.current = layersAfter({ layers: ahead.current ?? seq.layers!, fps: seq.fps }, ids, act);
    waiting.current++;
    void api
      .getState()
      .edit({ type: "layers", ids, act }, done, what)
      .finally(() => {
        if (--waiting.current) return;
        ahead.current = null;
        // Measured anew, also when it wasn't taken: the box goes back to where the thing is.
        setSettled((n) => n + 1);
      });
  };

  if (!here.length || !client.layerBox) return null;
  const pct = (v: number, of: number) => `${(v / of) * 100}%`;
  const place = (b: Box) => ({ left: pct(b.x0, seq.frame.width), top: pct(b.y0, seq.frame.height), width: pct(b.x1 - b.x0, seq.frame.width), height: pct(b.y1 - b.y0, seq.frame.height) });
  return (
    <div className={styles.picker} onPointerDown={press} onPointerEnter={() => setOver(true)} onPointerLeave={() => setOver(false)} data-layer-picker>
      {around && <div className={styles.around} style={place(around)} data-layer-group-box aria-hidden />}
      {(held ?? box) && (
        <div className={styles.picked} style={place((held ?? box)!)} data-layer-box data-editable={editable || undefined} aria-hidden>
          {editable && whole && CORNERS.map((c) => <span key={c} className={styles.corner} data-corner={c} />)}
        </div>
      )}
    </div>
  );
}
