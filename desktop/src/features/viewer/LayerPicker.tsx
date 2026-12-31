import { assetOf } from "../../domain/clips";
import { useEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { clipEnd, withLinked } from "../../domain/edits";
import { groupsMap, throughGroups, turnOf } from "../../domain/groupMotion";
import { barNow, filledReason, heldReason, layersAfter, placeOf, wordsOf, type LayerAct } from "../../domain/layerEdits";
import { barsFor, groupsOf, pathTo, type Layer, type LayerBar } from "../../domain/layers";
import { placedAt } from "../../domain/properties";
import type { Clip, Frames, Id, Project } from "../../domain/types";
import { useEditor, useEditorApi, type EditorState } from "../../state/store";
import { FieldWhy, isTheirs, useDraft, type Began } from "../../components/useDraft";
import { track } from "../timeline/track";
import { LayerBoxes, type Box } from "./layerBoxes";
import { useCarried } from "./useCarried";
import styles from "./Viewer.module.css";

/** At most this many of a selection are measured for its box, which grows as they come: each takes the engine a sixth of a second. */
const MEASURED = 60;
/** A group turns about its middle only when where each of its layers turns is known; one of more than this can't be turned here. */
const TURNED = 30;
/** This near (screen px, degrees) a drag meets a line, or a turn an upright one. */
const REACH = 6;
/** A layer covering this much of the frame is taken for a backdrop. */
const WHOLE = 0.8;

const union = (boxes: Box[]): Box | null =>
  boxes.length ? { x0: Math.min(...boxes.map((b) => b.x0)), y0: Math.min(...boxes.map((b) => b.y0)), x1: Math.max(...boxes.map((b) => b.x1)), y1: Math.max(...boxes.map((b) => b.y1)) } : null;

/** Where a clip's picture lies in the frame, scaled about its middle and then turned about it, with the groups it is in. */
function pictureOf({ sequence: seq, media }: Project, c: Clip, frame: Frames) {
  const p = placedAt(seq.frame, c, assetOf(media, c), frame);
  const by = groupsMap(seq, c.group, frame);
  const grown = p.scale * Math.hypot(by[0], by[1]);
  const [w, h] = [p.width * grown, p.height * grown];
  const [cx, cy] = [p.left + p.width / 2, p.top + p.height / 2];
  return { x: by[0] * cx + by[2] * cy + by[4] - w / 2, y: by[1] * cx + by[3] * cy + by[5] - h / 2, w, h, rotation: p.rotation + turnOf(by), opacity: p.opacity };
}
const within = (r: ReturnType<typeof pictureOf>, at: { x: number; y: number }) => {
  const turn = (-r.rotation * Math.PI) / 180;
  const [dx, dy] = [at.x - r.x - r.w / 2, at.y - r.y - r.h / 2];
  return Math.abs(dx * Math.cos(turn) - dy * Math.sin(turn)) <= r.w / 2 && Math.abs(dx * Math.sin(turn) + dy * Math.cos(turn)) <= r.h / 2;
};
const videoTrack = (ref: string) => Number(/^V(\d+)$/.exec(ref)?.[1] ?? 0);
/** The clips that show in a frame, topmost first. */
function footageAt({ sequence: seq }: Project, frame: Frames): Clip[] {
  const height = new Map(seq.tracks.filter((t) => !t.hidden).map((t) => [t.id, videoTrack(t.ref)]));
  return seq.clips.filter((c) => height.get(c.trackId) && frame >= c.start && frame < clipEnd(c)).sort((a, b) => height.get(b.trackId)! - height.get(a.trackId)!);
}

/** Whether a clip drawn over `l` hides it at a point of the frame: an upright, solid picture with nothing that lets it show through. */
function behindFootage(project: Project, l: Layer, at: { x: number; y: number }, frame: Frames): boolean {
  if (l.belowTrack === undefined) return false;
  const over = new Set(project.sequence.tracks.filter((t) => videoTrack(t.ref) > l.belowTrack!).map((t) => t.id));
  return footageAt(project, frame).some((c) => {
    if (!over.has(c.trackId) || c.text || c.seeThrough || project.media.find((m) => m.id === c.assetId)?.clear) return false;
    const r = pictureOf(project, c, frame);
    return r.rotation === 0 && r.opacity >= 1 && within(r, at);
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

/** How far `edges` have to go to meet the nearest of `lines`, when one is within reach, and which that is. */
function meets(edges: number[], lines: number[], reach: number): { by: number; line: number } | null {
  let best: { by: number; line: number } | null = null;
  for (const line of lines) for (const e of edges) if (Math.abs(line - e) <= Math.min(reach, best ? Math.abs(best.by) - 1e-6 : Infinity)) best = { by: line - e, line };
  return best;
}
/** A box moved so that its edges or middle meet those of the frame or of another thing, when they nearly do, and the lines they meet on. */
export function aligned(box: Box, frame: { width: number; height: number }, others: Box[], reach: number): { dx: number; dy: number; x: number | null; y: number | null } {
  const x = meets([(box.x0 + box.x1) / 2, box.x0, box.x1], [frame.width / 2, 0, frame.width, ...others.flatMap((o) => [o.x0, (o.x0 + o.x1) / 2, o.x1])], reach);
  const y = meets([(box.y0 + box.y1) / 2, box.y0, box.y1], [frame.height / 2, 0, frame.height, ...others.flatMap((o) => [o.y0, (o.y0 + o.y1) / 2, o.y1])], reach);
  return { dx: x?.by ?? 0, dy: y?.by ?? 0, x: x?.line ?? null, y: y?.line ?? null };
}

/** The words of a text, typed over it in the picture. Saved as in Properties; Escape leaves them as they were. */
function Retype({ words, size, style, onSave, onDone }: { words: string; size: string; style: CSSProperties; onSave: (v: string, began: Began<string>) => Promise<string | null>; onDone: () => void }) {
  const draft = useDraft<string, string>(words, (text, shown) => (text.trim() && text !== shown ? { value: text } : null), onSave, onDone);
  const text = draft.text ?? words;
  return (
    <span className={styles.retype} style={style} onPointerDown={(e) => e.stopPropagation()}>
      <textarea
        autoFocus
        aria-label="Words in the picture"
        aria-invalid={draft.why ? true : undefined}
        rows={text.split("\n").length}
        style={{ fontSize: size }}
        value={text}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => draft.type(e.currentTarget.value)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            e.currentTarget.blur();
          }
          if (e.key === "Escape" && isTheirs(e)) {
            draft.drop();
            onDone();
          }
        }}
        onBlur={() => (draft.text === undefined ? onDone() : draft.commit())}
      />
      <FieldWhy why={draft.why} />
    </span>
  );
}

/** What is selected, whatever it is: another value once anyone has selected anything since. */
const selection = (s: EditorState) => [s.selectedLayerIds, s.selectedClipIds, s.selectedCueId, s.selectedCut, s.selectedTransitionId, s.selectedAssetId];

/**
 * Over the paused picture: a click selects the text or graphic under it, else the footage, on the timeline too, and what
 * is selected has a box around it, with a dashed one round the group it is part of. Dragging the box moves it and a corner resizes it: the box goes with the
 * hand, and so does the picture where the engine can take the frame apart (useCarried.tsx); it is drawn anew when it is
 * let go. The engine says where each layer's ink is in this frame (layerBoxes.ts).
 */
export function LayerPicker({ project, frame, drawn = true }: { project: Project; frame: Frames; /** The engine has drawn this frame as the project is now. */ drawn?: boolean }) {
  const api = useEditorApi();
  const client = useEditor((s) => s.client);
  const picking = useEditor((s) => s.picking !== null);
  const selected = useEditor((s) => s.selectedLayerIds);
  const clipIds = useEditor((s) => s.selectedClipIds);
  const seq = project.sequence;
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  // Topmost first: drawing order, with those under a video track after all the others.
  const here = useMemo(
    () => [...(seq.layers ?? [])].filter((l) => !l.hidden && l.start <= frame && frame < l.end).reverse().sort((a, b) => (b.belowTrack ?? Infinity) - (a.belowTrack ?? Infinity) || 0),
    [seq.layers, frame],
  );
  const showing = useRef(here);
  showing.current = here;
  const boxes = useMemo(
    () =>
      new LayerBoxes(async (id, at) => {
        const asked = showing.current;
        const all = client.layerBoxes ? await client.layerBoxes(project.id, at) : null;
        // Everything in one answer: what it leaves out draws nothing.
        if (all) return new Map([...asked.map((l): [Id, null] => [l.id, null]), ...all]);
        return new Map([[id, (await client.layerBox?.(project.id, id, at)) ?? null]]);
      }),
    [client, project.id],
  );
  boxes.at(frame, seq.layers);

  const [box, setBox] = useState<Box | null>(null);
  const [around, setAround] = useState<Box | null>(null);
  const selectedBar = useEditor((s) => s.selectedLayerBar);
  const path = useMemo(() => barsFor(groups, selected, selectedBar), [groups, selected, selectedBar]);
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
  const [lines, setLines] = useState<{ x: number | null; y: number | null }>({ x: null, y: null });
  const [turning, setTurning] = useState(0);
  const [typing, setTyping] = useState<{ ids: Id[]; words: string; box: Box } | null>(null);
  // Typed over one frame: on another it closes, and what was typed is saved.
  useEffect(() => setTyping(null), [frame, project.id]);
  /** Where each layer of a group turns, from its place; it stays while its words and size do. */
  const middles = useRef(new Map<string, { x: number; y: number }>());
  const middleKey = (l: Layer) => [l.id, l.words, l.size, l.tracking, l.placed].join("|");
  const [mids, setMids] = useState<Record<Id, { x: number; y: number }> | null>(null);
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
      if (!holding.current && !waiting.current) {
        setHeld(null);
        setTurning(0);
      }
      if (rest.length < 2 || rest.length > MEASURED) return;
      const all = await Promise.all(rest.map((id) => boxes.box(id)));
      if (live && !all.includes(undefined)) setAround(union(all.filter((b) => !!b)));
    })();
    return () => {
      live = false;
    };
  }, [boxes, key, frame, seq.layers, settled]); // eslint-disable-line react-hooks/exhaustive-deps

  const bar = path?.at(-1);
  const carriedBy = !!bar?.layers.some((l) => l.carried);
  /** Why a hand can't do this here, or null: a group that moves can stretch it, or hold parts that move apart. */
  const byHand = (of: LayerBar, act: LayerAct): string | null => {
    if (!carriedBy) return null;
    try {
      throughGroups(seq, of, { ...act, at: frame } as LayerAct, of.group !== undefined && act.do === "move");
      return null;
    } catch (e) {
      return (e as Error).message;
    }
  };
  const holds = bar ? heldReason(bar) : null;
  const editable = !!bar && !holds && !picking && !bar.layers.some((l) => l.locked) && !filledReason(bar) && !byHand(bar, { do: "move", dx: 0, dy: 0 }) && !api.getState().unsupported("layers");
  useEffect(() => {
    let live = true;
    setMids(null);
    if (!whole || !editable || !bar.items || bar.layers.length > TURNED || !client.layerMiddle) return;
    void (async () => {
      const got: Record<Id, { x: number; y: number }> = {};
      for (const l of bar.layers) {
        const known = middles.current.get(middleKey(l));
        // In a group that moves, its middle in the picture is not where it rests.
        const at = known ? null : (l.carried ? null : boxes.middle(l.id)) ?? await client.layerMiddle!(project.id, l.id).catch(() => null);
        if (!live || (!known && !at)) return;
        const mid = known ?? { x: at!.x - l.x, y: at!.y - l.y };
        middles.current.set(middleKey(l), mid);
        got[l.id] = mid;
      }
      setMids(got);
    })();
    return () => {
      live = false;
    };
  }, [whole, editable, bar, client, project.id, boxes]);
  const carried = useCarried({ project, frame, ids: shown, box: whole && editable ? box : null, busy: holding, waiting, settled, drawn });
  const shapes = editable && !byHand(bar, { do: "grow", by: 1, about: { x: 0, y: 0 } });
  const turns = shapes && !byHand(bar, { do: "turn", by: 0 }) && whole && !bar.layers.some((l) => l.keys?.rotation?.length) && (!bar.items || !!mids);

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
      s.selectLayers(bar.layers.map((l) => l.id), bar.key);
      s.revealSelection();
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
    if (whole) return select(whole);
    // No text or graphic there: the footage is what was clicked.
    const clip = footageAt(project, frame).find((c) => {
      const r = pictureOf(project, c, frame);
      return r.opacity > 0 && within(r, { x, y });
    });
    if (!clip) return;
    api.getState().selectClips(withLinked(seq, [clip.id]));
    api.getState().revealSelection();
  };

  /** The last click's answer: which layer it was on can take a moment. */
  const picked = useRef<Promise<void>>(Promise.resolve());
  const last = useRef({ at: 0, x: 0, y: 0 });
  /** Two in the same place are a double click: the browser sends none, as the box under them is drawn anew in between. */
  const click = (x: number, y: number) => {
    const { at, ...was } = last.current;
    const now = performance.now();
    const twice = now - at < 500 && Math.hypot(x - was.x, y - was.y) < 12;
    last.current = { at: twice ? 0 : now, x, y };
    picked.current = pick(x, y);
    if (twice) void retype();
  };
  const press = (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || picking) return;
    const r = e.currentTarget.getBoundingClientRect();
    const per = seq.frame.width / r.width;
    const [x, y] = [(e.clientX - r.left) * per, (e.clientY - r.top) * per];
    const [fromX, fromY] = [e.clientX, e.clientY];
    const now = held ?? box;
    const corner = (e.target as HTMLElement).dataset.corner as (typeof CORNERS)[number] | undefined;
    const turn = (e.target as HTMLElement).dataset.turn !== undefined;
    if (holds && now && x >= now.x0 && x <= now.x1 && y >= now.y0 && y <= now.y1 && !bar!.layers.some((l) => l.locked)) {
      e.preventDefault();
      let told = false;
      return track(
        (ev) => {
          if (told || Math.hypot(ev.clientX - fromX, ev.clientY - fromY) < 3) return;
          told = true;
          api.getState().notify(holds);
        },
        () => (told ? undefined : click(x, y)),
        () => {},
      );
    }
    if (!editable || !now || (!corner && !turn && (x < now.x0 || x > now.x1 || y < now.y0 || y > now.y1))) return click(x, y);
    e.preventDefault();
    if (corner && !whole) return;
    // From where it is with what was let go before, saved or not.
    const from = { layers: ahead.current ?? seq.layers!, fps: seq.fps };
    const ids = bar.layers.map((l) => l.id);
    if (turn) return void turnBy(now, from, ids, r, per);
    const others = boxes.others(ids);
    let to: ReturnType<typeof dragged> | null = null;
    const stop = () => {
      holding.current = false;
      setHeld(waiting.current ? now : null);
      carried.back(now, turning);
      setLines({ x: null, y: null });
    };
    track(
      (ev) => {
        const [dx, dy] = [ev.clientX - fromX, ev.clientY - fromY];
        if (!to && Math.hypot(dx, dy) < 3) return;
        holding.current = true;
        to = dragged(now, corner, dx * per, dy * per);
        if (!corner && api.getState().snapping) {
          const to_ = aligned(to.box, seq.frame, others, REACH * per);
          to = dragged(now, corner, dx * per + to_.dx, dy * per + to_.dy);
          setLines({ x: to_.x, y: to_.y });
        }
        setHeld(to.box);
        carried.to(to.box, turning);
      },
      () => {
        setLines({ x: null, y: null });
        // Not dragged: a click, on what is under it.
        if (!to) return corner ? undefined : click(x, y);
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
  /** The handle over the box: the thing goes round with the pointer, and stops at upright and at each quarter. */
  const turnBy = (now: Box, from: { layers: Layer[]; fps: number }, ids: Id[], r: DOMRect, per: number) => {
    const mid = { x: (now.x0 + now.x1) / 2, y: (now.y0 + now.y1) / 2 };
    const was = turning;
    const last = barNow(from, ids)?.layers.at(-1);
    // Upright in the picture, with what its groups turn it.
    const own = (last?.turn ?? 0) + (last?.carried ? turnOf(groupsMap(seq, last.group, frame)) : 0);
    let by = 0;
    track(
      (ev) => {
        holding.current = true;
        // Straight up is no turn: that is where the handle is.
        const angle = (Math.atan2((ev.clientX - r.left) * per - mid.x, mid.y - (ev.clientY - r.top) * per) * 180) / Math.PI - was;
        const round = (v: number, to: number) => Math.round(v / to) * to;
        const stops = round(own + angle, ev.shiftKey ? 15 : 90);
        by = Math.round((ev.shiftKey || (api.getState().snapping && Math.abs(own + angle - stops) < REACH / 2) ? stops - own : angle) * 10) / 10;
        setHeld(now);
        setTurning(was + by);
        carried.to(now, was + by);
      },
      () => {
        holding.current = false;
        const at = barNow(from, ids);
        if (!by || !at) return;
        const place = placeOf(at);
        save(ids, { do: "turn", by, ...(bar?.items && mids ? { about: { x: mid.x - place.x, y: mid.y - place.y }, mids } : {}) }, `Turned ${bar?.label} by ${String(by).replace("-", "\u2212")}°`, `Turn ${bar?.label}`);
      },
      () => {
        holding.current = false;
        setTurning(was);
        setHeld(waiting.current ? now : null);
        carried.back(now, was);
      },
    );
  };
  /** A text pressed twice is typed over where it is. */
  const retype = async () => {
    await picked.current;
    const now = barNow(api.getState().project!.sequence, api.getState().selectedLayerIds);
    const words = now && !now.items && !api.getState().unsupported("layers") && !now.layers.some((l) => l.locked) ? wordsOf(now) : undefined;
    const last = here.find((l) => now?.layers.some((n) => n.id === l.id));
    const at = words !== undefined && last ? await boxes.box(last.id, true) : null;
    if (at) setTyping({ ids: now!.layers.map((l) => l.id), words: words!, box: at });
  };
  const save = (ids: Id[], did: LayerAct, done: string, what: string) => {
    const group = bar?.group;
    const act = carriedBy ? ({ ...did, at: frame } as LayerAct) : did;
    ahead.current = layersAfter({ ...seq, layers: ahead.current ?? seq.layers! }, ids, act, group);
    waiting.current++;
    void api
      .getState()
      // In the project it was dragged in: by now another may be open.
      .edit({ type: "layers", ids, group, act }, done, what, project.id)
      .finally(() => {
        if (--waiting.current) return;
        ahead.current = null;
        // Measured anew, also when it wasn't taken: the box goes back to where the thing is.
        setSettled((n) => n + 1);
      });
  };

  const footage = footageAt(project, frame);
  if (!(here.length || footage.length) || !client.layerBox) return null;
  const pct = (v: number, of: number) => `${(v / of) * 100}%`;
  const place = (b: Box) => ({ left: pct(b.x0, seq.frame.width), top: pct(b.y0, seq.frame.height), width: pct(b.x1 - b.x0, seq.frame.width), height: pct(b.y1 - b.y0, seq.frame.height) });
  return (
    <div className={styles.picker} onPointerDown={press} onPointerEnter={() => setOver(true)} onPointerLeave={() => setOver(false)} data-layer-picker>
      {carried.picture}
      {footage.filter((c) => clipIds.includes(c.id)).map((c) => {
        const r = pictureOf(project, c, frame);
        return <div key={c.id} className={styles.clipBox} style={{ ...place({ x0: r.x, y0: r.y, x1: r.x + r.w, y1: r.y + r.h }), rotate: `${r.rotation}deg` }} data-clip-box={c.id} aria-hidden />;
      })}
      {around && <div className={styles.around} style={place(around)} data-layer-group-box aria-hidden />}
      {lines.x !== null && <span className={styles.line} style={{ left: pct(lines.x, seq.frame.width), top: 0, bottom: 0 }} data-guide="x" aria-hidden />}
      {lines.y !== null && <span className={styles.line} style={{ top: pct(lines.y, seq.frame.height), left: 0, right: 0 }} data-guide="y" aria-hidden />}
      {(held ?? box) && !typing && (
        <div className={styles.picked} style={{ ...place((held ?? box)!), ...(turning ? { rotate: `${turning}deg` } : {}) }} data-layer-box data-editable={editable || undefined} aria-hidden>
          {turns && <span className={styles.turn} data-turn />}
          {shapes && whole && !turning && CORNERS.map((c) => <span key={c} className={styles.corner} data-corner={c} />)}
        </div>
      )}
      {typing && (
        <Retype
          key={typing.ids.join()}
          words={typing.words}
          size={`${((typing.box.y1 - typing.box.y0) / typing.words.split("\n").length / seq.frame.width) * 100}cqw`}
          style={place(typing.box)}
          onSave={(v, began) => api.getState().tryEdit({ type: "layers", ids: typing.ids, act: { do: "words", words: v } }, `Changed ${typing.words} to ${v}`, `Change the words of ${typing.words}`, began.project)}
          onDone={() => setTyping(null)}
        />
      )}
    </div>
  );
}
