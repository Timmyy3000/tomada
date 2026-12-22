import { memo, useCallback, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { ChevronDown, ChevronRight, Layers, Shapes, Type } from "lucide-react";
import { carriedReason, changesTo, patched, shiftBy, trimBy, type LayerAct } from "../../domain/layerEdits";
import { groupsOf, rowsOf, stateOf, type Layer, type LayerBar, type LayerRow } from "../../domain/layers";
import { formatCompact } from "../../domain/time";
import type { Frames, Id, Sequence } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { MovesBadge, movesOf } from "../effects/ClipFxBadge";
import { LayerMenu, LayerSwitches } from "./LayerState";
import { moveLabel, nearestSnap, snapTargets, trimLabel } from "./editMath";
import { snapThresholdFrames, timeToX, trimZoneWidth } from "./timelineMath";
import { track } from "./track";
import { inView, type Viewport } from "./viewport";
import styles from "./Timeline.module.css";
import css from "./LayerRows.module.css";

/** A title row's usual height (10D). */
export const LAYER_ROW = 30;

/** Narrower than this a bar shows no name, and then no arrow and no count (px). */
const NAME_MIN = 44;
const ARROW_MIN = 34;
const COUNT_MIN = 96;
/** Wide enough for what a group's own keys move, beside its name and count. */
const MOVES_MIN = 220;

/** The rows of layers over every clip, and of those put below a video track, by that track's number. */
export function useLayerRows(seq: Sequence): { over: LayerRow[]; below: Map<number, LayerRow[]> } {
  const open = useEditor((s) => s.openLayerGroups);
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  return useMemo(() => {
    // A group of the project can have layers on both sides of a track: its row goes with its highest.
    const at = (g: LayerBar) => g.layers.at(-1)!.belowTrack;
    const tracks = [...new Set(groups.map(at))].filter((t) => t !== undefined);
    return { over: rowsOf(groups.filter((g) => at(g) === undefined), open), below: new Map(tracks.map((t) => [t, rowsOf(groups.filter((g) => at(g) === t), open)])) };
  }, [groups, open]);
}

/** A bar being moved or trimmed: its layers as they would be, and the edge it has snapped to. */
interface Drag {
  layers: Map<Id, Layer>;
  /** How far all of it moves; 0 while it is trimmed. */
  by: Frames;
  guide: Frames | null;
}

/** The bar as the hand has it now; one with nothing in the drag is the same object, so it doesn't render again. */
function held(bar: LayerBar, drag: Drag | null): LayerBar {
  if (!drag || !bar.layers.some((l) => drag.layers.has(l.id))) return bar;
  const now = bar.layers.map((l) => drag.layers.get(l.id) ?? l);
  return { ...bar, layers: now, start: Math.min(...now.map((l) => l.start)), end: Math.max(...now.map((l) => l.end)), ...(bar.colors ? { colors: bar.colors.map((c) => ({ ...c, at: c.at + drag.by })) } : {}) };
}

type Grip = "move" | "start" | "end";

const sameIds = (bar: LayerBar, ids: readonly Id[]) => ids.length === bar.layers.length && bar.layers.every((l) => ids.includes(l.id));

/** Text and graphics layers as rows of bars: groups that open, in drawing order, looking like title clips. */
export const LayerRows = memo(function LayerRows({ rows, top, height, gap, ppf, width, headerWidth, fps, view }: { rows: LayerRow[]; top: number; height: number; gap: number; ppf: number; width: number; headerWidth: number; fps: number; view: Viewport }) {
  const api = useEditorApi();
  const root = useRef<HTMLDivElement>(null);
  const selected = useEditor((s) => s.selectedLayerIds);
  // While something is picked for the agent, the selection stays as it is, as for clips.
  const picking = useEditor((s) => s.picking !== null);
  const open = useEditor((s) => s.openLayerGroups);
  const stored = useEditor((s) => s.project?.sequence.layerGroups);
  const moves = useMemo(() => new Map((stored ?? []).map((g) => [g.path, movesOf(g.keyframes)])), [stored]);
  const [drag, setDrag] = useState<Drag | null>(null);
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
          shown = { layers: new Map(bar.layers.filter((l) => patches.has(l.id)).map((l) => [l.id, patched(l, patches.get(l.id)!)])), by: grip === "move" ? now.by : 0, guide: snap && now.by === to ? snap.target.frame : null };
          setDrag(shown);
        },
        () => {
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
  const [menu, setMenu] = useState<{ bar: LayerBar; x: number; y: number } | null>(null);
  const closeMenu = useCallback(() => setMenu(null), []);
  // Drawn wherever it is: a bar that goes takes the keyboard's place on the page with it.
  const at = document.activeElement;
  const focused = at instanceof HTMLElement && root.current?.contains(at) ? at.dataset.layerBar : undefined;
  const step = height + gap;
  return (
    <div ref={root} className={css.rows}>
      {/* Behind an open group's contents, as wide as the group. */}
      {rows.flatMap((row, i) => {
        let from = i + 1;
        return (row.opened ?? []).map(({ bar: still, rows: n }) => {
          const bar = held(still, drag);
          const y = top + from * step - gap;
          from += n;
          if (y > view.y1 || y + n * step < view.y0) return null;
          return <div key={`area:${bar.key}`} className={css.area} style={{ top: y, height: n * step, left: headerWidth + timeToX(bar.start, ppf) - 2, width: timeToX(bar.end - bar.start, ppf) + 2 }} data-layer-area={bar.key} aria-hidden />;
        });
      })}
      {rows.map((row, i) => {
        const y = top + i * step;
        if ((y > view.y1 || y + height < view.y0) && !(focused && row.bars.some((b) => b.key === focused))) return null;
        const kind = row.inside ? (row.bars.some((b) => b.layers.some((l) => l.kind === "text")) ? "text" : "shape") : row.bars.some((b) => b.items) ? "group" : row.bars.every((b) => b.layers[0]!.kind === "vector") ? "shape" : "text";
        const Icon = kind === "group" ? Layers : kind === "shape" ? Shapes : Type;
        return (
          <div key={row.key} className={styles.row} style={{ top: y, height }} data-layer-row={row.inside ? "inside" : "own"}>
            <div className={styles.header} style={{ height, width: headerWidth }}>
              {row.inside && <span className={css.stem} data-last={row.last || undefined} aria-hidden />}
              <span className={css.icon} data-inside={row.depth > 1 ? "deep" : row.depth ? "" : undefined} aria-hidden>
                <Icon size={row.inside ? 14 : 17} />
              </span>
              <LayerSwitches
                name={row.bars.length === 1 ? row.bars[0]!.label : `all ${row.bars.length} on this row`}
                bars={row.bars}
                group={row.inside}
                className={styles.trackBtn}
              />
            </div>
            <div
              className={styles.lane}
              style={{ left: headerWidth, width }}
              data-inside={row.inside ? "" : undefined}
              onPointerDown={(e) => {
                if (e.target === e.currentTarget && e.button === 0 && !picking) api.getState().selectClips([]);
              }}
            >
              {inView(drag ? row.bars.map((b) => held(b, drag)) : row.bars, view, (b) => [timeToX(b.start, ppf), timeToX(b.end, ppf)], (b) => b.key === focused).map((bar) => (
                <Bar
                  key={bar.key}
                  bar={bar}
                  moves={(bar.group !== undefined && moves.get(bar.group)) || ""}
                  ppf={ppf}
                  fps={fps}
                  headerWidth={headerWidth}
                  selected={sameIds(bar, selected)}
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
      {drag?.guide != null && <span className={styles.snapLine} style={{ left: headerWidth + timeToX(drag.guide, ppf) - 1, top: 0, bottom: 0 }} aria-hidden />}
      {menu && <LayerMenu bar={menu.bar} at={menu} onClose={closeMenu} />}
    </div>
  );
});

const Bar = memo(function Bar({ bar, moves, ppf, fps, headerWidth, selected, open, picking, sticks, onMenu, onGrab }: { bar: LayerBar; moves: string; ppf: number; fps: number; headerWidth: number; selected: boolean; open: boolean; picking: boolean; sticks: boolean; onMenu: (at: { bar: LayerBar; x: number; y: number }) => void; onGrab: (e: ReactPointerEvent, bar: LayerBar, grip: Grip) => void }) {
  const api = useEditorApi();
  const onSelect = () => !picking && api.getState().selectLayers(bar.layers.map((l) => l.id));
  const onToggle = bar.items ? () => api.getState().toggleLayerGroup(bar.key) : undefined;
  const width = Math.max(3, timeToX(bar.end - bar.start, ppf) - 2);
  // A bar too short for both edges and a middle only moves; Properties trims it.
  const zone = trimZoneWidth(width);
  const many = bar.layers.length > 1 && !bar.colors;
  const Arrow = open ? ChevronDown : ChevronRight;
  const [hidden, locked] = [stateOf(bar.layers, "hidden"), stateOf(bar.layers, "locked")];
  const what = `${bar.label}, ${bar.layers.length === 1 ? (bar.layers[0]!.kind === "text" ? "text" : "graphic") : `${bar.layers.length} layers`}, ${formatCompact(bar.start, fps)} to ${formatCompact(bar.end, fps)}${hidden === true ? ", hidden" : ""}${locked === true ? ", locked" : ""}${moves ? `, animated: ${moves}` : ""}`;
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
      data-selected={selected || undefined}
      data-open={open || undefined}
      data-hidden={hidden === true || undefined}
      onContextMenu={(e) => {
        e.preventDefault();
        if (picking) return;
        onSelect();
        // From the keyboard there is no pointer: the menu goes under the bar.
        const r = e.currentTarget.getBoundingClientRect();
        if (e.button === 2) onMenu({ bar, x: e.clientX, y: e.clientY });
        else onMenu({ bar, x: Math.max(r.left, 0), y: r.bottom + 4 });
      }}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.stopPropagation(); // the lane behind starts a marquee or clears the selection
        onSelect();
        // Its edge zones trim it, the rest moves it.
        if (!picking) onGrab(e, bar, ((e.target as HTMLElement).dataset.edge as Grip | undefined) ?? "move");
      }}
      onDoubleClick={onToggle}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          onSelect();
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
      {/* Stays in view while its bar does, however far the bar began to the left. Only a bar that can begin out of view
          needs it: each sticky name is a layer of its own to the browser, and a film has hundreds. */}
      <span className={css.name} style={sticks ? { position: "sticky", left: headerWidth } : undefined}>
        {onToggle && width > ARROW_MIN && (
          <button
            type="button"
            className={css.arrow}
            tabIndex={-1}
            aria-label={open ? `Close ${bar.label}` : `Open ${bar.label}`}
            onPointerDown={(e) => e.stopPropagation()}
            onDoubleClick={(e) => e.stopPropagation()}
            onClick={onToggle}
          >
            <Arrow size={14} strokeWidth={2.4} aria-hidden />
          </button>
        )}
        {width > NAME_MIN && <span className={css.text}>{bar.label}</span>}
        {moves && width > MOVES_MIN && <MovesBadge moves={moves} title="All of the group moves with these keys." />}
      </span>
      {!picking && locked === false && zone > 0 && (
        <>
          <span className={styles.handle} style={{ width: zone }} data-edge="start" aria-hidden />
          <span className={styles.handle} style={{ width: zone }} data-edge="end" aria-hidden />
        </>
      )}
      {many && width > COUNT_MIN && (
        <span className={css.count} aria-hidden>
          {bar.layers.length}
        </span>
      )}
    </div>
  );
});
