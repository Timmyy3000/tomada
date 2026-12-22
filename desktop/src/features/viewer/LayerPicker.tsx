import { useEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { barsWith, groupsOf } from "../../domain/layers";
import type { Frames, Id, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./Viewer.module.css";

export interface Box {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

/** At most this many of a selection are measured for its box: each takes the engine a third of a second. */
const MEASURED = 12;
/** A layer covering this much of the frame is taken for a backdrop. */
const WHOLE = 0.8;

/**
 * Over the paused picture: a click selects the text or graphic under it, and what is selected has a box around it. The
 * engine says where each layer's ink is in this frame; it is asked only for what a click or a selection needs, one
 * layer at a time, and what it said is kept until the frame or the project changes.
 */
export function LayerPicker({ project, frame }: { project: Project; frame: Frames }) {
  const api = useEditorApi();
  const client = useEditor((s) => s.client);
  const selected = useEditor((s) => s.selectedLayerIds);
  const seq = project.sequence;
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  // Topmost first: drawing order, with those under a video track after all the others.
  const here = useMemo(
    () => [...(seq.layers ?? [])].filter((l) => !l.hidden && l.start <= frame && frame < l.end).reverse().sort((a, b) => (b.belowTrack ?? Infinity) - (a.belowTrack ?? Infinity) || 0),
    [seq.layers, frame],
  );
  const known = useRef({ frame, layers: seq.layers, boxes: new Map<Id, Promise<Box | null>>() });
  if (known.current.frame !== frame || known.current.layers !== seq.layers) known.current = { frame, layers: seq.layers, boxes: new Map() };
  const measure = (id: Id): Promise<Box | null> => {
    const { boxes } = known.current;
    const had = boxes.get(id);
    if (had) return had;
    const asked = (client.layerBox?.(project.id, id, frame) ?? Promise.resolve(null)).catch(() => null);
    boxes.set(id, asked);
    return asked;
  };

  const [box, setBox] = useState<Box | null>(null);
  const shown = here.filter((l) => selected.includes(l.id)).map((l) => l.id);
  const shownKey = shown.join("|");
  useEffect(() => {
    let live = true;
    setBox(null);
    const got: Box[] = [];
    void (async () => {
      for (const id of shown.slice(0, MEASURED)) {
        const b = await measure(id);
        if (!live) return;
        if (!b) continue;
        got.push(b);
        setBox({ x0: Math.min(...got.map((g) => g.x0)), y0: Math.min(...got.map((g) => g.y0)), x1: Math.max(...got.map((g) => g.x1)), y1: Math.max(...got.map((g) => g.y1)) });
      }
    })();
    return () => {
      live = false;
    };
  }, [shownKey, frame, seq.layers]); // eslint-disable-line react-hooks/exhaustive-deps

  // With the pointer over the picture a click is likely: measure ahead, so it is answered from what is known.
  const [over, setOver] = useState(false);
  useEffect(() => {
    if (!over) return;
    let live = true;
    const timer = setTimeout(async () => {
      for (const l of here) if (live) await measure(l.id);
    }, 300);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [over, here]); // eslint-disable-line react-hooks/exhaustive-deps

  const clicks = useRef(0);
  const pick = async (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const r = e.currentTarget.getBoundingClientRect();
    const [x, y] = [((e.clientX - r.left) / r.width) * seq.frame.width, ((e.clientY - r.top) / r.height) * seq.frame.height];
    const mine = ++clicks.current;
    // At once: finding what is under the pointer can take a moment.
    api.getState().selectLayers([]);
    const at = known.current;
    const select = (id: Id) => {
      const found = barsWith(groups, id)!;
      const s = api.getState();
      if (found.group.items && !s.openLayerGroups.includes(found.group.key)) s.toggleLayerGroup(found.group.key);
      s.selectLayers(found.item.layers.map((i) => i.id));
    };
    // A shade or vignette over the whole picture is on top of everything: it is meant only where nothing else is.
    let whole: Id | null = null;
    for (const l of here) {
      const b = await measure(l.id);
      if (mine !== clicks.current || at !== known.current) return; // another click, or another frame, meanwhile
      if (!b || x < b.x0 || x > b.x1 || y < b.y0 || y > b.y1) continue;
      if ((b.x1 - b.x0) * (b.y1 - b.y0) < WHOLE * seq.frame.width * seq.frame.height) return select(l.id);
      whole ??= l.id;
    }
    if (whole) select(whole);
  };

  if (!here.length || !client.layerBox) return null;
  const pct = (v: number, of: number) => `${(v / of) * 100}%`;
  return (
    <div className={styles.picker} onPointerDown={(e) => void pick(e)} onPointerEnter={() => setOver(true)} onPointerLeave={() => setOver(false)} data-layer-picker>
      {box && (
        <div
          className={styles.picked}
          style={{ left: pct(box.x0, seq.frame.width), top: pct(box.y0, seq.frame.height), width: pct(box.x1 - box.x0, seq.frame.width), height: pct(box.y1 - box.y0, seq.frame.height) }}
          aria-hidden
        />
      )}
    </div>
  );
}
