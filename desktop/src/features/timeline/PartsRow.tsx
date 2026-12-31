import { sceneOf } from "../../domain/versions";
import { createContext, type MouseEvent as ReactMouseEvent, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { ChevronRight, EyeOff, Group, Lock } from "lucide-react";
import { MenuHeading, MenuItem, MenuSeparator } from "../../components/Menu";
import { partNamed, type Part } from "../../domain/parts";
import { formatCompact } from "../../domain/time";
import type { Frames } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { removePart, setPart, takeApart } from "./partEdits";
import { PlacedMenu, type MenuPlace } from "./PlacedMenu";
import { timeToX } from "./timelineMath";
import styles from "./Timeline.module.css";
import css from "./PartsRow.module.css";

/** A row of parts. */
export const PART_LANE = 26;
/** From this width (px) a bar has room for how many things are in it. */
const COUNTED = 90;

/** What anything in a closed part does with the pointer: it is the whole part that is meant. */
export interface PartHands {
  down: (e: ReactPointerEvent<HTMLElement>, path: string) => void;
  menu: (e: ReactMouseEvent<HTMLElement>, path: string) => void;
  /** Goes inside, and then selects what was clicked there. */
  open: (path: string, then?: () => void) => void;
}
const NO_HANDS: RefObject<PartHands> = { current: { down: () => {}, menu: () => {}, open: () => {} } };
export const PartHandsContext = createContext(NO_HANDS);

/** Parts of the film as bars above the tracks, as groups of text have: a press takes the whole, its arrow goes inside. */
export function PartsRow({ parts, top, ppf, width, headerWidth, fps, by, hands }: { parts: readonly Part[]; top: number; ppf: number; width: number; headerWidth: number; fps: number; /** The part in the hand, and how far it is. */ by: { path: string; by: Frames } | null; hands: RefObject<PartHands> }) {
  const api = useEditorApi();
  const selected = useEditor((s) => s.selectedPart);
  const opened = useEditor((s) => s.openedPart);
  const picking = useEditor((s) => s.picking !== null);
  return (
    <div className={styles.row} style={{ top, height: PART_LANE }} data-parts="">
      <div className={styles.header} style={{ height: PART_LANE, width: headerWidth }} data-head>
        <span className={`${styles.kind} ${css.kind}`} title="Groups: what is in one moves together">
          <Group size={15} aria-hidden />
        </span>
      </div>
      <div className={styles.lane} style={{ left: headerWidth, width }} role="group" aria-label="Groups" data-inside="">
        {parts.map((p) => {
          const open = p.path === opened;
          const start = p.start + (by?.path === p.path ? by.by : 0);
          const w = Math.max(18, timeToX(p.end - p.start, ppf) - 2);
          const toggle = () => (open ? close(api, p.path) : hands.current.open(p.path));
          const state = `${p.hidden ? ", hidden" : ""}${p.locked ? ", locked" : ""}`;
          return (
            <div
              key={p.path}
              className={css.bar}
              style={{ left: timeToX(start, ppf), width: w }}
              role="button"
              tabIndex={0}
              aria-pressed={p.path === selected}
              aria-expanded={open}
              aria-label={`${p.path}, group of ${p.count}, ${formatCompact(p.start, fps)} to ${formatCompact(p.end, fps)}${state}`}
              title={w < COUNTED ? p.path : undefined}
              data-part-bar={p.path}
              data-selected={p.path === selected || undefined}
              data-hidden={p.hidden || undefined}
              onContextMenu={(e) => {
                e.preventDefault();
                if (!picking) hands.current.menu(e, p.path);
              }}
              onPointerDown={(e) => hands.current.down(e, p.path)}
              onDoubleClick={toggle}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  api.getState().selectPart(p.path);
                } else if ((e.key === "ArrowRight" && !open) || (e.key === "ArrowLeft" && open)) {
                  e.preventDefault();
                  e.stopPropagation();
                  toggle();
                }
              }}
            >
              <button type="button" tabIndex={-1} className={css.arrow} aria-label={`${open ? "Close" : "Open"} ${p.path}`} aria-expanded={open} onPointerDown={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()} onClick={toggle}>
                <ChevronRight size={12} aria-hidden />
              </button>
              <span className={css.name}>{p.path}</span>
              {w > COUNTED && (
                <span className={css.count} aria-hidden>
                  {p.count}
                </span>
              )}
              {p.locked && <Lock size={11} aria-hidden />}
              {p.hidden && <EyeOff size={11} aria-hidden />}
            </div>
          );
        })}
      </div>
    </div>
  );
}

/** Out of a part again: it is what is selected then. */
export function close(api: ReturnType<typeof useEditorApi>, path: string) {
  api.getState().openPart(null);
  api.getState().selectPart(path);
}

/** What is done to all of a part. */
export function PartMenu({ path, at, back, hands, onClose }: { path: string; at: MenuPlace; back: HTMLElement; hands: RefObject<PartHands>; onClose: () => void }) {
  const api = useEditorApi();
  const part = useEditor((s) => partNamed(s.project!.sequence, path));
  const open = useEditor((s) => s.openedPart === path);
  /** In a scene none can be made. */
  const inside = useEditor((s) => sceneOf(s.project!.id) !== null);
  if (!part) return null;
  const locked = part.locked ? "It’s locked." : null;
  const run = (f: () => unknown) => () => {
    onClose();
    back.focus();
    void f();
  };
  return (
    <PlacedMenu label={path} at={at} width={236} first onClose={onClose}>
      <MenuHeading>{path}</MenuHeading>
      <MenuItem keys={open ? "Esc" : "Right"} onClick={run(() => (open ? close(api, path) : hands.current.open(path)))}>
        {open ? "Close group" : "Open group"}
      </MenuItem>
      <MenuSeparator />
      <MenuItem onClick={run(() => setPart(api, part, "hidden", !part.hidden))}>{part.hidden ? "Show" : "Hide"}</MenuItem>
      <MenuItem onClick={run(() => setPart(api, part, "locked", !part.locked))}>{part.locked ? "Unlock" : "Lock"}</MenuItem>
      <MenuItem keys="Ctrl+Shift+G" reason={locked} onClick={run(() => takeApart(api, path))}>
        Ungroup
      </MenuItem>
      {!api.getState().unsupported("makeScene") && !inside && (
        <MenuItem keys="Ctrl+Alt+G" reason={locked} onClick={run(() => (api.getState().selectPart(path), api.getState().makeScene()))}>
          Make a scene
        </MenuItem>
      )}
      <MenuSeparator />
      <MenuItem keys="Del" danger reason={locked} onClick={run(() => removePart(api, part))}>
        Delete all of it
      </MenuItem>
    </PlacedMenu>
  );
}
