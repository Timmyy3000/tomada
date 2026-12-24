import { useEffect } from "react";
import { X } from "lucide-react";
import { IconButton } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { OverlayScroll } from "../../components/OverlayScroll";
import { isEditable } from "../../app/spaceKey";
import { keyLabel } from "../../platform";
import { useEditor, useEditorApi } from "../../state/store";
import { SHORTCUT_GROUPS } from "./shortcuts";
import styles from "./ShortcutsSheet.module.css";

/** `?` opens the sheet, except while typing or with a modifier other than Shift. */
export function isShortcutsKey(e: Pick<globalThis.KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "target">): boolean {
  return e.key === "?" && !e.ctrlKey && !e.metaKey && !e.altKey && !isEditable(e.target);
}

/** Shows the sheet while the store says so (? key, Help → Keyboard shortcuts). */
export function ShortcutsHost() {
  const open = useEditor((s) => s.shortcuts);
  const api = useEditorApi();
  useEffect(() => {
    if (open) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (!isShortcutsKey(e) || e.defaultPrevented) return;
      e.preventDefault();
      api.getState().openShortcuts();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [api, open]);
  return open ? <ShortcutsSheet onClose={() => api.getState().closeShortcuts()} /> : null;
}

/** A dialog that lists every shortcut and gesture. Escape and ? close it. */
export function ShortcutsSheet({ onClose }: { onClose: () => void }) {
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "?") return;
      e.preventDefault();
      e.stopPropagation();
      onClose();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);
  return (
    <DialogFrame title="Keyboard shortcuts" bare width={720} onClose={onClose}>
      <header className={styles.header}>
        <h2 className={styles.title}>Keyboard shortcuts</h2>
        <IconButton label="Close" data-first onClick={onClose}>
          <X size={18} />
        </IconButton>
      </header>
      {/* Focusable so the list scrolls from the keyboard. */}
      <OverlayScroll wrapperClassName={styles.scroll} className={styles.body} tabIndex={0} aria-label="Shortcuts" role="region">
        <div className={styles.columns}>
          {SHORTCUT_GROUPS.map((g) => (
            <section key={g.title} className={styles.group}>
              <h3 className={styles.groupTitle}>{g.title}</h3>
              <dl className={styles.list}>
                {g.items.map((s) => (
                  <div key={s.action} className={styles.row}>
                    <dt>{s.action}</dt>
                    <dd>
                      {s.keys.map((k, i) => (
                        <span key={k}>
                          {i > 0 && <span className={styles.or}> or </span>}
                          <kbd className={styles.kbd}>{keyLabel(k)}</kbd>
                        </span>
                      ))}
                    </dd>
                  </div>
                ))}
              </dl>
            </section>
          ))}
        </div>
      </OverlayScroll>
    </DialogFrame>
  );
}
