import { Fragment, memo, useCallback, useContext, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { ChevronRight } from "lucide-react";
import { LayerIcon, whatMainly } from "../../components/LayerIcon";
import { PointerReadout } from "../../components/PointerReadout";
import { carriedReason, changesTo, patched, shiftBy, trimBy, type LayerAct } from "../../domain/layerEdits";
import { groupsOf, layersTarget, rowsOf, stateOf, type Layer, type LayerBar, type LayerRow } from "../../domain/layers";
import { arrivalsOf, movedWord, wordsIn } from "../../domain/arrivals";
import { formatCompact } from "../../domain/time";
import { carried, type Hangs } from "../../domain/moments";
import type { Frames, Id, Sequence } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { BarLit } from "./AgentMarks";
import { Keep } from "./Keep";
import { TiedKeys, Ties, tiedTo, useLost } from "./Moments";
import { HeadSwitch, LayerMenu, type GroupToggle } from "./LayerState";
import { byHow, clock, movedBy, trimmedTo } from "./names";
import { moveLabel, nearestSnap, snapTargets, trimLabel } from "./editMath";
import { underHead, type MenuPlace } from "./PlacedMenu";
import { snapThresholdFrames, tallRow, timeToX, trimZoneWidth } from "./timelineMath";
import { track } from "./track";
import { ROW_GAP } from "./useTrackReorder";
import { inView, type Viewport } from "./viewport";
import { PartHandsContext } from "./PartsRow";
import styles from "./Timeline.module.css";
import css from "./LayerRows.module.css";

/** Usual heights: a row of text or of groups, one of single graphics, one inside an open group; and the gap under the last. */
const TEXT_ROW = 30;
const GRAPHIC_ROW = 26;
const INSIDE_ROW = 24;
const INSIDE_GAP = 3;
/** An open group's room begins this far above its first row. */
const INSIDE_PAD = 4;

/** Where each row goes from the first one's top, the rooms of open groups behind them, and where the next thing begins. */
export interface LayerPlaces {
  rows: { top: number; height: number }[];
  areas: { bar: LayerBar; top: number; height: number }[];
  height: number;
}
export const usualRow = (row: LayerRow) => (row.inside ? INSIDE_ROW : row.bars.every((b) => !b.items && b.layers[0]!.kind !== "text") ? GRAPHIC_ROW : TEXT_ROW);
export function placeRows(rows: readonly LayerRow[], scale: number, gap: number): LayerPlaces {
  const at: LayerPlaces = { rows: [], areas: [], height: 0 };
  // The open groups of the last row outside any: how many rows of theirs are still to come.
  let rooms: { bar: LayerBar; rows: number }[] = [];
  let left = 0;
  for (const row of rows) {
    if (row.depth === 0) rooms = (row.opened ?? []).slice();
    else if (left === 0) {
      const room = rooms.shift()!;
      left = room.rows;
      at.areas.push({ bar: room.bar, top: at.height, height: 0 });
      at.height += INSIDE_PAD;
    }
    const height = tallRow(usualRow(row), scale);
    at.rows.push({ top: at.height, height });
    at.height += height + (row.depth === 0 ? gap : INSIDE_GAP);
    if (row.depth > 0 && --left === 0) {
      const area = at.areas.at(-1)!;
      area.height = at.height - area.top;
      at.height += gap;
    }
  }
  return at;
}

/** Narrower than this a bar shows no name, and no count (px). */
const NAME_MIN = 44;
const COUNT_MIN = 96;
/** From this wide a bar has room for what it is beside its name. */
const ICON_MIN = 72;

/** As wide on the whole as this for each word (px), a bar shows them where they arrive. */
const WORD_MIN = 24;
/** The line of a word that is there at once stands this far in: the edge itself trims. */
const WORD_EDGE = 9;

/** Some rows of layers and where each goes. */
export interface PlacedRows {
  rows: LayerRow[];
  places: LayerPlaces;
}
/** The rows of layers over every clip, and of those put below a video track, by that track's number. */
export function useLayerRows(seq: Sequence): { over: PlacedRows; below: Map<number, PlacedRows> } {
  const open = useEditor((s) => s.openLayerGroups);
  const scale = useEditor((s) => s.rowScale);
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  return useMemo(() => {
    // A group of the project can have layers on both sides of a track: its row goes with its highest.
    const at = (g: LayerBar) => g.layers.at(-1)!.belowTrack;
    const placed = (under: number | undefined): PlacedRows => {
      const rows = rowsOf(groups.filter((g) => at(g) === under), open);
      return { rows, places: placeRows(rows, scale, ROW_GAP) };
    };
    const tracks = [...new Set(groups.map(at))].filter((t) => t !== undefined);
    return { over: placed(undefined), below: new Map(tracks.map((t) => [t, placed(t)])) };
  }, [groups, open, scale]);
}

interface OpenMenu {
  key: string;
  name: string;
  bars: readonly LayerBar[];
  group?: GroupToggle | undefined;
  at: MenuPlace;
  anchor?: HTMLElement;
  back: HTMLElement;
}

/** A bar being moved or trimmed: its layers as they would be, and the edge it has snapped to. */
interface Drag {
  layers: Map<Id, Layer>;
  /** How far all of it moves; 0 while it is trimmed. */
  by: Frames;
  /** Those of `layers` of which only the end goes along, with a moment. */
  edge?: ReadonlySet<Id>;
  guide: Frames | null;
  /** What it says, by the pointer. */
  readout: { x: number; y: number; says: string; detail?: string };
}

/** The bar as the hand has it now; one with nothing in the drag is the same object, so it doesn't render again. */
function held(bar: LayerBar, drag: Pick<Drag, "layers" | "by"> | null): LayerBar {
  if (!drag || !bar.layers.some((l) => drag.layers.has(l.id))) return bar;
  const now = bar.layers.map((l) => drag.layers.get(l.id) ?? l);
  return { ...bar, layers: now, start: Math.min(...now.map((l) => l.start)), end: Math.max(...now.map((l) => l.end)), ...(bar.colors ? { colors: bar.colors.map((c) => ({ ...c, at: c.at + (now[0]!.start === bar.layers[0]!.start ? 0 : drag.by) })) } : {}) };
}

type Grip = "move" | "start" | "end";

const sameIds = (bar: LayerBar, ids: readonly Id[]) => ids.length === bar.layers.length && bar.layers.every((l) => ids.includes(l.id));

/** Text and graphics layers as rows of bars: groups that open, in drawing order, looking like title clips. */
export const LayerRows = memo(function LayerRows({ of: { rows, places }, top, ppf, width, headerWidth, fps, view, by }: { of: PlacedRows; top: number; ppf: number; width: number; headerWidth: number; fps: number; view: Viewport; /** In the hand: the part, or the moments that layers start on, and how far it is. */ by?: { path: string; by: Frames } | { on: readonly Id[]; at: Frames; by: Frames } | null }) {
  const api = useEditorApi();
  const root = useRef<HTMLDivElement>(null);
  const selected = useEditor((s) => s.selectedLayerIds);
  const selectedBar = useEditor((s) => s.selectedLayerBar);
  /** With a group and the one thing in it both on screen, the one that was meant. */
  const selectedPart = useEditor((s) => s.selectedPart);
  const openedPart = useEditor((s) => s.openedPart);
  const isSelected = (b: LayerBar) => (sameIds(b, selected) && (selectedBar === null || b.key === selectedBar)) || (selectedPart !== null && b.layers[0]!.part === selectedPart);
  // While something is picked for the agent, the selection stays as it is, as for clips.
  const picking = useEditor((s) => s.picking !== null);
  const open = useEditor((s) => s.openLayerGroups);
  const stored = useEditor((s) => s.project?.sequence.layerGroups);
  /** When a group's own keys are, which move all of it, by its path. */
  const groupKeys = useMemo(() => new Map((stored ?? []).flatMap((g) => (g.keyframes?.length ? [[g.path, [...new Set(g.keyframes.flatMap((t) => t.keys.map((k) => k.at)))]] as const] : []))), [stored]);
  const [drag, setDrag] = useState<Drag | null>(null);
  /** What is in the hand: a bar of these, or the part they are in. */
  const inHand = useMemo((): Pick<Drag, "layers" | "by" | "edge"> | null => {
    if (drag || !by) return drag;
    const all = rows.flatMap((r) => r.layers);
    if ("path" in by) return { layers: new Map(all.filter((l) => l.part === by.path).map((l) => [l.id, { ...l, start: l.start + by.by, end: l.end + by.by }])), by: by.by };
    const now = all.map((l) => [l, carried(l, by.on, by.at, by.by)] as const).filter(([l, to]) => l !== to);
    // Where only an end goes along, nothing in the bar moves.
    return { layers: new Map(now.map(([l, to]) => [l.id, to])), by: by.by, edge: new Set(now.filter(([l, to]) => l.start === to.start).map(([l]) => l.id)) };
  }, [drag, by, rows]);
  /** Let go: it stays where it is until the project says so too, and says nothing any more. */
  const [letGo, setLet] = useState(false);
  const grab = useCallback(
    (e: ReactPointerEvent, bar: LayerBar, grip: Grip) => {
      const s = api.getState();
      if (s.tool !== "select" || s.unsupported("layers") || bar.layers.some((l) => l.locked)) return;
      const from = e.clientX;
      const { id: projectId, sequence: seq, media } = s.project!;
      const mine = new Set(bar.layers.map((l) => l.id));
      const others = [...new Set((seq.layers ?? []).filter((l) => !mine.has(l.id)).flatMap((l) => [l.start, l.end]))].map((frame) => ({ frame, label: "" }));
      const targets = [...snapTargets(seq, media, [], s.frame), ...others];
      const edges = grip === "move" ? [bar.start, bar.end] : [bar[grip]];
      // "By so much", worked out anew when it is saved: what is shown may be a change ahead of the project, or behind it.
      const plan = (raw: Frames): { act: LayerAct; by: Frames } => {
        const by = grip === "move" ? shiftBy(bar, raw) : trimBy(bar, grip, raw);
        return { act: grip === "move" ? { do: "shift", by } : { do: "trim", edge: grip, by }, by };
      };
      setLet(false);
      let now: ReturnType<typeof plan> | null = null;
      let shown: Drag | null = null;
      let fixed = grip === "move" ? carriedReason(bar, "shift") : null;
      const still = !!fixed;
      track(
        (ev) => {
          if (!now && Math.abs(ev.clientX - from) < 3) return;
          if (still) {
            if (fixed) api.getState().notify(fixed);
            fixed = null;
            return;
          }
          const raw = Math.round((ev.clientX - from) / ppf);
          const snap = api.getState().snapping ? nearestSnap(edges.map((x) => x + raw), targets, snapThresholdFrames(ppf)) : null;
          const to = raw + (snap?.offset ?? 0);
          now = plan(to);
          const patches = new Map(changesTo(bar, now.act).map((c) => [c.id, c.patch]));
          shown = { layers: new Map(bar.layers.filter((l) => patches.has(l.id)).map((l) => [l.id, patched(l, patches.get(l.id)!)])), by: grip === "move" ? now.by : 0, guide: snap && now.by === to ? snap.target.frame : null, readout: { x: ev.clientX, y: ev.clientY, ...(grip === "move" ? movedBy(bar.start + now.by, now.by, seq.fps) : trimmedTo(grip, bar.start + (grip === "start" ? now.by : 0), bar.end + (grip === "end" ? now.by : 0), now.by, seq.fps)) } };
          setDrag(shown);
        },
        () => {
          setLet(true);
          if (!now?.by) return setDrag(null);
          const left = { ...shown!, guide: null };
          setDrag(left);
          const label = grip === "move" ? moveLabel([bar.label], now.by, seq.fps) : trimLabel(bar.label, grip, now.by, seq.fps);
          // It stays where it was let go until the project says so too.
          void api.getState().edit({ type: "layers", ids: bar.layers.map((l) => l.id), group: bar.group, act: now.act }, label, `${grip === "move" ? "Move" : "Trim"} ${bar.label}`, projectId).finally(() => setDrag((d) => (d === left ? null : d)));
        },
        () => setDrag(null),
      );
    },
    [api, ppf],
  );
  /** The open menu, of a bar or of a row (by its key). */
  const [menu, setMenu] = useState<OpenMenu | null>(null);
  const closeMenu = useCallback(() => setMenu(null), []);
  // Drawn wherever it is: a bar that goes takes the keyboard's place on the page with it.
  const at = document.activeElement;
  const focused = at instanceof HTMLElement && root.current?.contains(at) ? at.dataset.layerBar : undefined;
  return (
    <div ref={root} className={css.rows}>
      {/* Behind an open group's contents, across the whole time. */}
      {places.areas.map((area) => {
        const y = top + area.top;
        if (y > view.y1 || y + area.height < view.y0) return null;
        return <div key={`area:${area.bar.key}`} className={css.area} style={{ top: y, height: area.height, left: headerWidth, width }} data-layer-area={area.bar.key} aria-hidden />;
      })}
      {rows.map((row, i) => {
        const { top: down, height } = places.rows[i]!;
        const y = top + down;
        if ((y > view.y1 || y + height < view.y0) && !(focused && row.bars.some((b) => b.key === focused))) return null;
        const first = row.bars[0]!.label;
        const name = row.bars.length === 1 ? first : `all ${row.bars.length} on this row`;
        // Its arrow opens every group on it, and closes them once all are open.
        const groups = row.bars.filter((b) => b.items);
        const shut = groups.filter((b) => !open.includes(b.key));
        const lit = selected.length > 0 && row.bars.some(isSelected);
        const group = groups.length ? { open: !shut.length, toggle: () => (shut.length ? shut : groups).forEach((b) => api.getState().toggleLayerGroup(b.key)) } : undefined;
        return (
          <div key={row.key} className={styles.row} style={{ top: y, height }} data-layer-row={row.inside ? "inside" : "own"}>
            {/* Neither the zoom nor the scroll changes it, so they don't draw it again. */}
            <Keep deps={[row, open, height, headerWidth, lit, menu, picking]}>
              {() => (
                <div className={styles.header} style={{ height, width: headerWidth }} data-head data-inside={row.inside ? "" : undefined} data-on={lit || undefined}>
                  {group && (
                    <button type="button" className={styles.arrow} aria-label={`${group.open ? "Close" : "Open"} ${groups.length === 1 ? groups[0]!.label : `${groups.length} groups`}`} aria-expanded={group.open} onClick={group.toggle}>
                      <ChevronRight size={12} aria-hidden />
                    </button>
                  )}
                  <button
                    type="button"
                    className={styles.kind}
                    aria-label={`${picking ? "Pick row" : "Row"} of ${name}`}
                    aria-haspopup={picking ? undefined : "menu"}
                    aria-expanded={picking ? undefined : menu?.key === row.key}
                    title={picking ? `Pick ${name}` : `${name}. Click for its menu.`}
                    onClick={(e) => (picking ? api.getState().completePick(layersTarget(row.bars.length === 1 ? first : `${first} and ${row.bars.length - 1} more`, row.layers)) : setMenu(menu?.key === row.key ? null : { key: row.key, name, bars: row.bars, group, at: underHead(e.currentTarget), anchor: e.currentTarget, back: e.currentTarget }))}
                  >
                    <LayerIcon of={row.layers} size={row.inside ? 13 : 15} />
                  </button>
                  <HeadSwitch name={name} bars={row.bars} group={row.inside} />
                </div>
              )}
            </Keep>
            <div
              className={styles.lane}
              style={{ left: headerWidth, width }}
              data-inside={row.inside ? "" : undefined}
              data-dim={stateOf(row.layers, "hidden") === true || undefined}
              onPointerDown={(e) => {
                if (e.target === e.currentTarget && e.button === 0 && !picking) api.getState().selectClips([]);
              }}
            >
              {inView(inHand ? row.bars.map((b) => held(b, inHand)) : row.bars, view, (b) => [timeToX(b.start, ppf), timeToX(b.end, ppf)], (b) => b.key === focused).map((bar) => (
                <Bar
                  key={bar.key}
                  bar={bar}
                  keys={bar.group === undefined ? undefined : groupKeys.get(bar.group)}
                  tied={bar.group === undefined ? undefined : stored?.find((g) => g.path === bar.group)?.tied}
                  by={inHand && bar.layers.every((l) => inHand.layers.has(l.id) && !inHand.edge?.has(l.id)) ? inHand.by : 0}
                  part={bar.layers[0]!.part}
                  opened={openedPart}
                  ppf={ppf}
                  fps={fps}
                  headerWidth={headerWidth}
                  selected={isSelected(bar)}
                  open={!!bar.items && open.includes(bar.key)}
                  sticks={timeToX(bar.start, ppf) < view.left}
                  picking={picking}
                  onMenu={setMenu}
                  onGrab={grab}
                />
              ))}
            </div>
          </div>
        );
      })}
      {drag?.guide != null && <span className={styles.snapLine} style={{ left: headerWidth + timeToX(drag.guide, ppf), top: 4, bottom: 8 }} aria-hidden />}
      {drag && !letGo && (
        <PointerReadout x={drag.readout.x} y={drag.readout.y} detail={drag.readout.detail}>
          {drag.readout.says}
        </PointerReadout>
      )}
      {menu && <LayerMenu name={menu.name} bars={menu.bars} group={menu.group} at={menu.at} anchor={menu.anchor ?? null} back={menu.back} onClose={closeMenu} />}
    </div>
  );
});

/** In the middle of a sentence. */
const said = (what: string) => (/^\d/.test(what) ? what : what.toLowerCase());

const Bar = memo(function Bar({ bar, keys, tied, by, part, opened, ppf, fps, headerWidth, selected, open, picking, sticks, onMenu, onGrab }: { bar: LayerBar; /** When the group's own keys are, and how far a hand has moved them. */ keys: readonly Frames[] | undefined; /** Those that hang on a moment. */ tied: readonly Hangs[] | undefined; by: Frames; /** The part of the film it is in. */ part: string | undefined; /** The part that is open now. */ opened: string | null; ppf: number; fps: number; headerWidth: number; selected: boolean; open: boolean; picking: boolean; sticks: boolean; onMenu: (menu: OpenMenu) => void; onGrab: (e: ReactPointerEvent, bar: LayerBar, grip: Grip) => void }) {
  const api = useEditorApi();
  const lost = useLost();
  const onSelect = () => (picking ? api.getState().completePick(layersTarget(bar.label, bar.layers)) : api.getState().selectLayers(bar.layers.map((l) => l.id), bar.key));
  const hands = useContext(PartHandsContext);
  /** The part it is in, while that goes as one. */
  const closed = part !== undefined && part !== opened && !picking ? part : null;
  const onToggle = bar.items ? () => api.getState().toggleLayerGroup(bar.key) : undefined;
  const width = Math.max(3, timeToX(bar.end - bar.start, ppf) - 2);
  // A bar too short for both edges and a middle only moves; Properties trims it.
  const zone = trimZoneWidth(width);
  const many = bar.layers.length > 1 && !bar.colors;
  const [hidden, locked] = [stateOf(bar.layers, "hidden"), stateOf(bar.layers, "locked")];
  // Words that arrive one by one: each where it does, with a line to drag it by.
  const [held, setHeld] = useState<{ i: number; at: Frames[]; x: number; y: number } | null>(null);
  const line = bar.layers.length === 1 ? bar.layers[0]! : undefined;
  const own = line && arrivalsOf(line);
  const arrives = own && (held?.at ?? own);
  const inWords = arrives && line && arrives.length > 1 && width >= arrives.length * WORD_MIN ? wordsIn(line) : null;
  const grabWord = (e: ReactPointerEvent, i: number) => {
    if (e.button !== 0 || picking) return;
    e.stopPropagation(); // the bar would move
    onSelect();
    const s = api.getState();
    if (s.tool !== "select" || locked !== false || s.unsupported("layers")) return;
    const from = e.clientX;
    const { id } = s.project!;
    let now = own!;
    track(
      (ev) => {
        now = movedWord(own!, i, (ev.clientX - from) / ppf, bar.end - bar.start);
        setHeld({ i, at: now, x: ev.clientX, y: ev.clientY });
      },
      () => {
        if (now[i] === own![i]) return setHeld(null);
        const left = { i, at: now, x: NaN, y: NaN };
        setHeld(left);
        const word = `“${wordsIn(line!)[i]!}”`;
        // It stays where it was let go until the project says so too.
        void s.edit({ type: "layers", ids: [line!.id], act: { do: "arrive", times: now } }, `${word} arrives ${byHow(now[i]! - own![i]!, fps)}`, `Move ${word}`, id).finally(() => setHeld((h) => (h === left ? null : h)));
      },
      () => setHeld(null),
    );
  };
  const what = `${picking ? "Pick " : ""}${bar.label}, ${bar.layers.length === 1 ? said(whatMainly(bar.layers)) : `${bar.layers.length} layers`}, ${formatCompact(bar.start, fps)} to ${formatCompact(bar.end, fps)}${hidden === true ? ", hidden" : ""}${locked === true ? ", locked" : ""}${keys ? ", animated" : ""}${tiedTo(bar.layers, tied, lost)}`;
  return (
    <div
      className={css.bar}
      style={{ left: timeToX(bar.start, ppf), width }}
      role="button"
      tabIndex={0}
      aria-pressed={selected}
      aria-expanded={onToggle && open}
      aria-label={what}
      title={width < COUNT_MIN ? bar.label : undefined}
      data-layer-bar={bar.key}
      data-name={bar.label}
      data-layers={bar.layers.map((l) => l.id).join(" ")}
      data-tone={bar.layers.every((l) => l.kind === "text") ? "text" : undefined}
      data-selected={selected || undefined}
      data-open={open || undefined}
      data-hidden={hidden === true || undefined}
      data-part={part !== undefined || undefined}
      data-away={(opened !== null && part !== opened) || undefined}
      onContextMenu={(e) => {
        e.preventDefault();
        if (picking) return;
        if (closed !== null) return hands.current.menu(e, closed);
        onSelect();
        // From the keyboard there is no pointer: the menu goes under the bar.
        const r = e.currentTarget.getBoundingClientRect();
        const at = e.button === 2 ? { x: e.clientX, y: e.clientY } : { x: Math.max(r.left, 0), y: r.bottom + 4 };
        onMenu({ key: bar.key, name: bar.label, bars: [bar], group: onToggle && { open, toggle: onToggle }, at, back: e.currentTarget });
      }}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        if (closed !== null) return hands.current.down(e, closed);
        e.stopPropagation(); // the lane behind starts a marquee or clears the selection
        // The composer takes the keyboard back once something is picked: the bar doesn't.
        if (picking) e.preventDefault();
        onSelect();
        // Its edge zones trim it, the rest moves it.
        if (!picking) onGrab(e, bar, ((e.target as HTMLElement).dataset.edge as Grip | undefined) ?? "move");
      }}
      onDoubleClick={closed !== null ? () => hands.current.open(closed, onSelect) : onToggle}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          if (closed !== null) api.getState().selectPart(closed);
          else onSelect();
        } else if (onToggle && ((e.key === "ArrowRight" && !open) || (e.key === "ArrowLeft" && open))) {
          e.preventDefault();
          e.stopPropagation();
          onToggle();
        }
      }}
    >
      {bar.colors?.slice(0, -1).map((c, i) => (
        <span key={c.at} className={css.color} style={{ left: timeToX(c.at - bar.start, ppf), width: timeToX(bar.colors![i + 1]!.at - c.at, ppf), background: c.color }} aria-hidden />
      ))}
      <BarLit bar={bar} width={width} ppf={ppf} />
      {inWords?.map((w, i) => {
        const x = timeToX(arrives![i]!, ppf);
        const next = Math.min(...arrives!.filter((t) => t > arrives![i]!), bar.end - bar.start);
        return (
          <Fragment key={i}>
            <span className={css.word} data-first={x < WORD_EDGE || undefined} style={{ left: x, width: Math.max(0, timeToX(next, ppf) - x) }}>
              {w}
            </span>
            {!picking && closed === null && <span className={css.arrival} style={{ left: Math.max(x, WORD_EDGE) }} data-word={i} data-held={held?.i === i || undefined} onPointerDown={(e) => grabWord(e, i)} aria-hidden />}
          </Fragment>
        );
      })}
      {held && !Number.isNaN(held.x) && (
        <PointerReadout x={held.x} y={held.y} detail={byHow(held.at[held.i]! - own![held.i]!, fps)}>
          “{wordsIn(line!)[held.i]}” {clock(bar.start + Math.round(held.at[held.i]!), fps)}
        </PointerReadout>
      )}
      {/* Stays in view while its bar does, however far the bar began to the left. Only a bar that can begin out of view
          needs it: each sticky name is a layer of its own to the browser, and a film has hundreds. */}
      <span className={css.name} style={sticks ? { position: "sticky", left: headerWidth } : undefined}>
        {width > ICON_MIN && !many && bar.layers[0]!.what && (
          <span className={css.what}>
            <LayerIcon of={bar.layers} size={13} />
          </span>
        )}
        {width > NAME_MIN && !inWords && <span className={css.text}>{bar.label}</span>}
        {many && width > COUNT_MIN && (
          <span className={css.count} aria-hidden>
            {bar.layers.length}
          </span>
        )}
      </span>
      <Ties of={bar.layers} start={bar.start} by={by} ppf={ppf} />
      {/* As a title's keys, at its foot. */}
      {keys?.map((at) => (
        <span key={at} className={styles.keyframe} style={{ left: timeToX(at + by - bar.start, ppf) }} data-group-key aria-hidden />
      ))}
      <TiedKeys of={tied} start={bar.start - by} ppf={ppf} />
      {!picking && closed === null && locked === false && zone > 0 && (
        <>
          <span className={styles.handle} style={{ width: zone }} data-edge="start" aria-hidden />
          <span className={styles.handle} style={{ width: zone }} data-edge="end" aria-hidden />
        </>
      )}
    </div>
  );
});
