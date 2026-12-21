import { useCallback, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { Ellipsis, PanelLeftClose, PanelRightClose } from "lucide-react";
import { IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { AgentHeaderActions } from "../../features/agent/AgentPanel";
import { focusMenu, onMenuKeyDown } from "../../features/agent/shared";
import { beginTabPress, useDockDrag } from "./drag";
import { PANEL_LABEL, usePanelSlot } from "./panels";
import { stripTabs } from "./model";
import { useLayout } from "./store";
import { useEditor } from "../../state/store";
import { headerSlotRef } from "./headerSlots";
import { stackId } from "./ids";
import type { PanelId, Side, Stack } from "./types";
import styles from "./StackView.module.css";

/** Focus a panel's tab once the layout has re-rendered. */
export function focusTabSoon(panel: PanelId) {
  setTimeout(() => document.getElementById(`tab-${panel}`)?.focus(), 0);
}

const names = (tabs: PanelId[]) => tabs.map((t) => PANEL_LABEL[t]).join(" and ");

function PanelMenu({ panel }: { panel: PanelId }) {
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
  // Hidden panels (View, Hide) are off the strip; their bodies stay mounted below.
  const hidden = useLayout((l) => l.layout.hidden);
  const strip = stripTabs(hidden, stack);
  // Effects (17A) and Text (18A) show in Media's place while the wand or the T is selected.
  const takeover = useEditor((s) => (s.railTool === "effects" ? "Effects" : s.railTool === "text" ? "Text" : null));
  const tabLabel = (panel: PanelId) => (panel === "media" && takeover ? takeover : PANEL_LABEL[panel]);

  const onPointerDown = (panel: PanelId) => (e: PointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0 || !e.isPrimary) return;
    beginTabPress(panel, { x: e.clientX, y: e.clientY, pointerId: e.pointerId }, (moved) => {
      suppressClick.current = true;
      setTimeout(() => (suppressClick.current = false), 0);
      if (moved) focusTabSoon(panel);
    });
  };

  const onTabKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const i = strip.indexOf(stack.active);
    const n = strip.length;
    const next = e.key === "ArrowRight" ? (i + 1) % n : e.key === "ArrowLeft" ? (i - 1 + n) % n : e.key === "Home" ? 0 : e.key === "End" ? n - 1 : -1;
    if (next < 0) return;
    e.preventDefault();
    const panel = strip[next]!;
    useLayout.getState().setActive(panel);
    document.getElementById(`tab-${panel}`)?.focus();
  };

  return (
    <div className={styles.stack} style={style} id={stackId(side, stackIndex)} data-dock-stack={`${side}:${stackIndex}`}>
      <div className={styles.header} data-dock-header>
        <div className={styles.tabs} role="tablist" aria-label={`${names(strip)} panels`} onKeyDown={onTabKey}>
          {strip.map((panel) => (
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
              title={`${tabLabel(panel)}. Drag to move.`}
              onPointerDown={onPointerDown(panel)}
              onClick={() => {
                if (suppressClick.current) return;
                useLayout.getState().setActive(panel);
              }}
            >
              {tabLabel(panel)}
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
