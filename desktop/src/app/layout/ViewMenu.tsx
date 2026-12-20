import { useCallback, useState } from "react";
import { Check } from "lucide-react";
import { Popover } from "../../components/Popover";
import { focusMenu, onMenuKeyDown } from "../../features/agent/shared";
import { useEditor, useEditorApi } from "../../state/store";
import { isMediaShown, isVisible } from "./model";
import { useLayout } from "./store";
import type { PanelId } from "./types";
import styles from "./ViewMenu.module.css";

const PANEL_LABELS: [PanelId, string][] = [
  ["media", "Media"],
  ["agent", "Agent"],
  ["properties", "Properties"],
];

/** Toolbar View menu: show or hide panels, and reset the layout. */
export function ViewMenu() {
  const api = useEditorApi();
  const layout = useLayout((s) => s.layout);
  const railTool = useEditor((s) => s.railTool);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  // Media alone in its stack also needs its rail tool selected (model.isMediaShown).
  const shown = (p: PanelId) => (p === "media" ? isMediaShown(layout, railTool) : isVisible(layout, p));

  const toggle = (p: PanelId) => {
    const l = useLayout.getState();
    if (shown(p)) l.hidePanel(p);
    else {
      l.focusPanel(p);
      if (p === "media") api.getState().setRailTool("media");
    }
    setOpen(false);
  };

  return (
    <Popover
      open={open}
      onClose={close}
      label="View"
      placement="below"
      align="end"
      trigger={
        <button type="button" data-popover-trigger className={styles.trigger} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          View
        </button>
      }
    >
      <div role="menu" aria-label="View" className={styles.menu} ref={focusMenu} onKeyDown={onMenuKeyDown}>
        {PANEL_LABELS.map(([id, label]) => (
          <button key={id} type="button" role="menuitemcheckbox" aria-checked={shown(id)} className={styles.row} onClick={() => toggle(id)}>
            <span className={styles.checkSlot}>{shown(id) && <Check size={14} aria-hidden />}</span>
            <span className={styles.name}>{label}</span>
          </button>
        ))}
        <div role="separator" className={styles.separator} />
        <button
          type="button"
          role="menuitem"
          className={styles.row}
          onClick={() => {
            useLayout.getState().reset();
            setOpen(false);
          }}
        >
          <span className={styles.checkSlot} />
          <span className={styles.name}>Reset layout</span>
        </button>
      </div>
    </Popover>
  );
}
