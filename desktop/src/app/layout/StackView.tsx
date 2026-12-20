import { useCallback, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { Ellipsis, PanelLeftClose, PanelRightClose } from "lucide-react";
import { IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { AgentHeaderActions } from "../../features/agent/AgentPanel";
import { focusMenu, onMenuKeyDown } from "../../features/agent/shared";
import { locate, movePanel, SIDES, type DockDest } from "./model";
import { beginTabPress, useDockDrag } from "./drag";
import { PANEL_LABEL, usePanelSlot } from "./panels";
import { useLayout } from "./store";
import { headerSlotRef } from "./headerSlots";
import { stackId } from "./ids";
import { splitRefusal } from "./room";
import type { Layout, PanelId, Side, Stack } from "./types";
import styles from "./StackView.module.css";

/** Focus a panel's tab once the layout has re-rendered. */
export function focusTabSoon(panel: PanelId) {
  setTimeout(() => document.getElementById(`tab-${panel}`)?.focus(), 0);
}

const names = (tabs: PanelId[]) => tabs.map((t) => PANEL_LABEL[t]).join(" and ");

/** Every place the panel menu can send a panel, minus the ones that would change nothing. */
export function menuDestinations(layout: Layout, panel: PanelId): { label: string; dest: DockDest }[] {
  const out: { label: string; dest: DockDest }[] = [];
  // A new stack at the bottom of the panel's own column is the same as "Split below" the last
  // stack, so only the other column is offered here.
  const own = locate(layout, panel)?.side;
  for (const side of SIDES) if (side !== own) out.push({ label: `Move to ${side}`, dest: { kind: "column", side } });
  for (const side of SIDES) {
    layout[side].stacks.forEach((stack, stackIndex) => {
      const others = stack.tabs.filter((t) => t !== panel);
      if (others.length === 0) return;
      if (!stack.tabs.includes(panel)) out.push({ label: `Group with ${names(stack.tabs)}`, dest: { kind: "tab", side, stackIndex } });
      out.push({ label: `Split above ${names(others)}`, dest: { kind: "split", side, stackIndex, edge: "top" } });
      out.push({ label: `Split below ${names(others)}`, dest: { kind: "split", side, stackIndex, edge: "bottom" } });
    });
  }
  return out.filter((o) => movePanel(layout, panel, o.dest) !== layout);
}

function PanelMenu({ panel }: { panel: PanelId }) {
  const layout = useLayout((s) => s.layout);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  const label = `${PANEL_LABEL[panel]} panel options`;
  return (
    <Popover
      open={open}
      onClose={close}
      label={label}
      placement="below"
      align="end"
      trigger={
        <IconButton label={label} data-popover-trigger aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          <Ellipsis size={16} />
        </IconButton>
      }
    >
      {open && (
        <div role="menu" aria-label={label} className={styles.menu} ref={focusMenu} onKeyDown={onMenuKeyDown}>
          {menuDestinations(layout, panel).map(({ label: text, dest }, i) => {
            // Refused items stay focusable (aria-disabled) so the reason can be read.
            const refused = splitRefusal(layout, panel, dest);
            const reasonId = `${panel}-move-reason-${i}`;
            return (
              <button
                key={text}
                type="button"
                role="menuitem"
                className={styles.menuRow}
                aria-disabled={refused ? true : undefined}
                aria-describedby={refused ? reasonId : undefined}
                onClick={() => {
                  if (refused) return;
                  setOpen(false);
                  useLayout.getState().movePanel(panel, dest);
                  focusTabSoon(panel);
                }}
              >
                <span>{text}</span>
                {refused && (
                  <span id={reasonId} className={styles.menuReason}>
                    {refused}
                  </span>
                )}
              </button>
            );
          })}
          <div role="separator" className={styles.separator} />
          <button
            type="button"
            role="menuitem"
            className={styles.menuRow}
            onClick={() => {
              setOpen(false);
              useLayout.getState().hidePanel(panel);
            }}
          >
            Hide {PANEL_LABEL[panel]}
          </button>
        </div>
      )}
    </Popover>
  );
}

function TabSlot({ panel, shown }: { panel: PanelId; shown: boolean }) {
  const ref = usePanelSlot(panel, shown);
  return <div className={styles.body} role="tabpanel" id={`panel-${panel}`} aria-labelledby={`tab-${panel}`} hidden={!shown} ref={ref} />;
}

/** One tab group: a tab bar you can drag tabs out of, and the bodies of its panels. */
export function StackView({
  side,
  stackIndex,
  stack,
  first,
  style,
  onCollapse,
}: {
  side: Side;
  stackIndex: number;
  stack: Stack;
  /** The top stack carries the column's collapse button. */
  first: boolean;
  style?: CSSProperties;
  onCollapse: (side: Side) => void;
}) {
  const dragging = useDockDrag((s) => s.drag?.panel);
  const suppressClick = useRef(false);
  const slotRef = useMemo(() => headerSlotRef(stack.active), [stack.active]);

  const onPointerDown = (panel: PanelId) => (e: PointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0 || !e.isPrimary) return;
    beginTabPress(panel, { x: e.clientX, y: e.clientY, pointerId: e.pointerId }, (moved) => {
      suppressClick.current = true;
      setTimeout(() => (suppressClick.current = false), 0);
      if (moved) focusTabSoon(panel);
    });
  };

  const onTabKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const i = stack.tabs.indexOf(stack.active);
    const n = stack.tabs.length;
    const next = e.key === "ArrowRight" ? (i + 1) % n : e.key === "ArrowLeft" ? (i - 1 + n) % n : e.key === "Home" ? 0 : e.key === "End" ? n - 1 : -1;
    if (next < 0) return;
    e.preventDefault();
    const panel = stack.tabs[next]!;
    useLayout.getState().setActive(panel);
    document.getElementById(`tab-${panel}`)?.focus();
  };

  return (
    <div className={styles.stack} style={style} id={stackId(side, stackIndex)} data-dock-stack={`${side}:${stackIndex}`}>
      <div className={styles.header} data-dock-header>
        <div className={styles.tabs} role="tablist" aria-label={`${names(stack.tabs)} panels`} onKeyDown={onTabKey}>
          {stack.tabs.map((panel) => (
            <button
              key={panel}
              type="button"
              role="tab"
              id={`tab-${panel}`}
              aria-controls={`panel-${panel}`}
              aria-selected={stack.active === panel}
              tabIndex={stack.active === panel ? 0 : -1}
              className={styles.tab}
              data-dragging={dragging === panel || undefined}
              title={`${PANEL_LABEL[panel]}. Drag to move.`}
              onPointerDown={onPointerDown(panel)}
              onClick={() => {
                if (suppressClick.current) return;
                useLayout.getState().setActive(panel);
              }}
            >
              {PANEL_LABEL[panel]}
            </button>
          ))}
        </div>
        <div className={styles.actions}>
          {stack.active === "agent" && <AgentHeaderActions />}
          {/* The active panel can put its own actions here (Media's Import). */}
          <span className={styles.slot} key={stack.active} ref={slotRef} />
          <PanelMenu panel={stack.active} />
          {first && (
            <IconButton id={`collapse-${side}`} label={`Collapse ${side} panel`} onClick={() => onCollapse(side)}>
              {side === "left" ? <PanelLeftClose size={16} /> : <PanelRightClose size={16} />}
            </IconButton>
          )}
        </div>
      </div>
      {/* Every tab body stays in place, hidden when inactive, so nothing remounts on switching. */}
      {stack.tabs.map((panel) => (
        <TabSlot key={panel} panel={panel} shown={stack.active === panel} />
      ))}
    </div>
  );
}
