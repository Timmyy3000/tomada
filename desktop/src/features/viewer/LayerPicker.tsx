import { useEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { clipEnd } from "../../domain/edits";
import { barsFor, groupsOf, pathTo, type Layer } from "../../domain/layers";
import { placedAt } from "../../domain/properties";
import type { Frames, Id, Project } from "../../domain/types";
import { useEditor, useEditorApi, type EditorState } from "../../state/store";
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

/** What is selected, whatever it is: another value once anyone has selected anything since. */
const selection = (s: EditorState) => [s.selectedLayerIds, s.selectedClipIds, s.selectedCueId, s.selectedCut, s.selectedTransitionId, s.selectedAssetId];

/**
 * Over the paused picture: a click selects the text or graphic under it, and what is selected has a box around it, with
 * a dashed one round the group it is part of. The engine says where each layer's ink is in this frame (layerBoxes.ts).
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
  useEffect(() => {
    let live = true;
    setBox(null);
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
      if (rest.length < 2 || rest.length > MEASURED) return;
      const all = await Promise.all(rest.map((id) => boxes.box(id)));
      if (live && !all.includes(undefined)) setAround(union(all.filter((b) => !!b)));
    })();
    return () => {
      live = false;
    };
  }, [boxes, key, frame, seq.layers]); // eslint-disable-line react-hooks/exhaustive-deps

  // With the pointer over the picture a click is likely: measure ahead, so it is answered from what is known.
  const [over, setOver] = useState(false);
  useEffect(() => {
    if (!over || picking) return;
    const timer = setTimeout(() => here.forEach((l) => void boxes.box(l.id)), 300);
    return () => clearTimeout(timer);
  }, [over, picking, here, boxes]);

  const clicks = useRef(0);
  const pick = async (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || picking) return;
    const r = e.currentTarget.getBoundingClientRect();
    const [x, y] = [((e.clientX - r.left) / r.width) * seq.frame.width, ((e.clientY - r.top) / r.height) * seq.frame.height];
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

  if (!here.length || !client.layerBox) return null;
  const pct = (v: number, of: number) => `${(v / of) * 100}%`;
  const place = (b: Box) => ({ left: pct(b.x0, seq.frame.width), top: pct(b.y0, seq.frame.height), width: pct(b.x1 - b.x0, seq.frame.width), height: pct(b.y1 - b.y0, seq.frame.height) });
  return (
    <div className={styles.picker} onPointerDown={(e) => void pick(e)} onPointerEnter={() => setOver(true)} onPointerLeave={() => setOver(false)} data-layer-picker>
      {around && <div className={styles.around} style={place(around)} data-layer-group-box aria-hidden />}
      {box && <div className={styles.picked} style={place(box)} data-layer-box aria-hidden />}
    </div>
  );
}
