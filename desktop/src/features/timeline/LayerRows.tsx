import { memo, useCallback, useMemo, useRef, useState } from "react";
import { ChevronDown, ChevronRight, Layers, Shapes, Type } from "lucide-react";
import { groupsOf, rowsOf, stateOf, type LayerBar, type LayerRow } from "../../domain/layers";
import { formatCompact } from "../../domain/time";
import type { Id, Sequence } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { LayerMenu, LayerSwitches } from "./LayerState";
import { timeToX } from "./timelineMath";
import { inView, type Viewport } from "./viewport";
import styles from "./Timeline.module.css";
import css from "./LayerRows.module.css";

/** A title row's height (10D). */
export const LAYER_ROW = 30;

/** Narrower than this a bar shows no name, and then no arrow and no count (px). */
const NAME_MIN = 44;
const ARROW_MIN = 34;
const COUNT_MIN = 96;

/** The rows of layers over every clip, and of those put below a video track, by that track's number. */
export function useLayerRows(seq: Sequence): { over: LayerRow[]; below: Map<number, LayerRow[]> } {
  const open = useEditor((s) => s.openLayerGroups);
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  return useMemo(() => {
    const at = (g: LayerBar) => g.layers[0]!.belowTrack;
    const tracks = [...new Set(groups.map(at))].filter((t) => t !== undefined);
    return { over: rowsOf(groups.filter((g) => at(g) === undefined), open), below: new Map(tracks.map((t) => [t, rowsOf(groups.filter((g) => at(g) === t), open)])) };
  }, [groups, open]);
}

const sameIds = (bar: LayerBar, ids: readonly Id[]) => ids.length === bar.layers.length && bar.layers.every((l) => ids.includes(l.id));

/** Text and graphics layers as rows of bars: groups that open, in drawing order, looking like title clips. */
export const LayerRows = memo(function LayerRows({ rows, top, gap, ppf, width, headerWidth, fps, view }: { rows: LayerRow[]; top: number; gap: number; ppf: number; width: number; headerWidth: number; fps: number; view: Viewport }) {
  const api = useEditorApi();
  const root = useRef<HTMLDivElement>(null);
  const selected = useEditor((s) => s.selectedLayerIds);
  // While something is picked for the agent, the selection stays as it is, as for clips.
  const picking = useEditor((s) => s.picking !== null);
  const open = useEditor((s) => s.openLayerGroups);
  const [menu, setMenu] = useState<{ bar: LayerBar; x: number; y: number } | null>(null);
  const closeMenu = useCallback(() => setMenu(null), []);
  // Drawn wherever it is: a bar that goes takes the keyboard's place on the page with it.
  const at = document.activeElement;
  const focused = at instanceof HTMLElement && root.current?.contains(at) ? at.dataset.layerBar : undefined;
  const step = LAYER_ROW + gap;
  return (
    <div ref={root} className={css.rows}>
      {/* Behind an open group's contents, as wide as the group. */}
      {rows.flatMap((row, i) => {
        let from = i + 1;
        return (row.opened ?? []).map(({ bar, rows: n }) => {
          const y = top + from * step - gap;
          from += n;
          if (y > view.y1 || y + n * step < view.y0) return null;
          return <div key={`area:${bar.key}`} className={css.area} style={{ top: y, height: n * step, left: headerWidth + timeToX(bar.start, ppf) - 2, width: timeToX(bar.end - bar.start, ppf) + 2 }} data-layer-area={bar.key} aria-hidden />;
        });
      })}
      {rows.map((row, i) => {
        const y = top + i * step;
        if ((y > view.y1 || y + LAYER_ROW < view.y0) && !(focused && row.bars.some((b) => b.key === focused))) return null;
        const kind = row.inside ? (row.bars.some((b) => b.layers.some((l) => l.kind === "text")) ? "text" : "shape") : row.bars.some((b) => b.items) ? "group" : row.bars.every((b) => b.layers[0]!.kind === "vector") ? "shape" : "text";
        const Icon = kind === "group" ? Layers : kind === "shape" ? Shapes : Type;
        return (
          <div key={row.key} className={styles.row} style={{ top: y, height: LAYER_ROW }} data-layer-row={row.inside ? "inside" : "own"}>
            <div className={styles.header} style={{ height: LAYER_ROW, width: headerWidth }}>
              {row.inside && <span className={css.stem} data-last={row.last || undefined} aria-hidden />}
              <span className={css.icon} data-inside={row.depth > 1 ? "deep" : row.depth ? "" : undefined} aria-hidden>
                <Icon size={row.inside ? 14 : 17} />
              </span>
              <LayerSwitches
                name={row.bars.length === 1 ? row.bars[0]!.label : `all ${row.bars.length} on this row`}
                layers={row.layers}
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
              {inView(row.bars, view, (b) => [timeToX(b.start, ppf), timeToX(b.end, ppf)], (b) => b.key === focused).map((bar) => (
                <Bar
                  key={bar.key}
                  bar={bar}
                  ppf={ppf}
                  fps={fps}
                  headerWidth={headerWidth}
                  selected={sameIds(bar, selected)}
                  open={!!bar.items && open.includes(bar.key)}
                  sticks={timeToX(bar.start, ppf) < view.left}
                  picking={picking}
                  onMenu={setMenu}
                />
              ))}
            </div>
          </div>
        );
      })}
      {menu && <LayerMenu name={menu.bar.label} layers={menu.bar.layers} at={menu} onClose={closeMenu} />}
    </div>
  );
});

const Bar = memo(function Bar({ bar, ppf, fps, headerWidth, selected, open, picking, sticks, onMenu }: { bar: LayerBar; ppf: number; fps: number; headerWidth: number; selected: boolean; open: boolean; picking: boolean; sticks: boolean; onMenu: (at: { bar: LayerBar; x: number; y: number }) => void }) {
  const api = useEditorApi();
  const onSelect = () => !picking && api.getState().selectLayers(bar.layers.map((l) => l.id));
  const onToggle = bar.items ? () => api.getState().toggleLayerGroup(bar.key) : undefined;
  const width = Math.max(3, timeToX(bar.end - bar.start, ppf) - 2);
  const many = bar.layers.length > 1 && !bar.colors;
  const Arrow = open ? ChevronDown : ChevronRight;
  const [hidden, locked] = [stateOf(bar.layers, "hidden"), stateOf(bar.layers, "locked")];
  const what = `${bar.label}, ${bar.layers.length === 1 ? (bar.layers[0]!.kind === "text" ? "text" : "graphic") : `${bar.layers.length} layers`}, ${formatCompact(bar.start, fps)} to ${formatCompact(bar.end, fps)}${hidden === true ? ", hidden" : ""}${locked === true ? ", locked" : ""}`;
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
      </span>
      {many && width > COUNT_MIN && (
        <span className={css.count} aria-hidden>
          {bar.layers.length}
        </span>
      )}
    </div>
  );
});
