import { useCallback, useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { X } from "lucide-react";
import { IconButton } from "../../components/Button";
import { isEditable } from "../../app/spaceKey";
import { SHORTCUT_GROUPS } from "./shortcuts";
import styles from "./ShortcutsSheet.module.css";

/** `?` opens the sheet, except while typing or with a modifier other than Shift. */
export function isShortcutsKey(e: Pick<globalThis.KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "target">): boolean {
  return e.key === "?" && !e.ctrlKey && !e.metaKey && !e.altKey && !isEditable(e.target);
}

/** The "?" button for a top bar, and the `?` key. Owns the sheet's open state. */
export function ShortcutsButton() {
  const [open, setOpen] = useState(false);
  const returnTo = useRef<HTMLElement | null>(null);
  const show = useCallback(() => {
    returnTo.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    setOpen(true);
  }, []);
  const close = useCallback(() => {
    setOpen(false);
    returnTo.current?.focus();
    returnTo.current = null;
  }, []);
  useEffect(() => {
    if (open) return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (!isShortcutsKey(e) || e.defaultPrevented) return;
      e.preventDefault();
      show();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, show]);
  return (
    <>
      <IconButton label="Keyboard shortcuts  ?" aria-keyshortcuts="?" aria-haspopup="dialog" aria-expanded={open} onClick={show}>
        <span className={styles.glyph} aria-hidden>
          ?
        </span>
      </IconButton>
      {open && <ShortcutsSheet onClose={close} />}
    </>
  );
}

/** A modal sheet that lists every shortcut and gesture. Escape closes it. */
export function ShortcutsSheet({ onClose }: { onClose: () => void }) {
  const titleId = useId();
  const boxRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    boxRef.current?.querySelector<HTMLElement>("button")?.focus();
  }, []);
  // If focus ever leaves the sheet (to <body>, say), the editor's window key handlers must still not act behind it.
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      const box = boxRef.current;
      if (!box || (e.target instanceof Node && box.contains(e.target))) return;
      e.stopPropagation();
      e.preventDefault();
      if (e.key === "Escape" || e.key === "?") onClose();
      else if (e.key === "Tab") box.querySelector<HTMLElement>("button")?.focus();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [onClose]);
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    // The editor's own keys (J/K/L, F, S…) don't act behind the sheet.
    e.stopPropagation();
    if (e.key === "Escape" || e.key === "?") {
      e.preventDefault();
      onClose();
      return;
    }
    if (e.key !== "Tab") return;
    // One focusable control (Close) plus the scrolling list: keep Tab inside.
    const focusables = [...(boxRef.current?.querySelectorAll<HTMLElement>("button, [tabindex='0']") ?? [])];
    const i = focusables.indexOf(document.activeElement as HTMLElement);
    const next = focusables[(i + (e.shiftKey ? -1 : 1) + focusables.length) % focusables.length];
    e.preventDefault();
    next?.focus();
  };
  return (
    <div className={styles.scrim} onPointerDown={(e) => e.target === e.currentTarget && onClose()}>
      <div ref={boxRef} className={styles.box} tabIndex={-1} role="dialog" aria-modal="true" aria-labelledby={titleId} onKeyDown={onKeyDown}>
        <header className={styles.header}>
          <h2 id={titleId} className={styles.title}>
            Keyboard shortcuts
          </h2>
          <IconButton label="Close" onClick={onClose}>
            <X size={16} />
          </IconButton>
        </header>
        {/* Focusable so the list scrolls from the keyboard. */}
        <div className={styles.body} tabIndex={0} aria-label="Shortcuts" role="region">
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
                          <kbd className={styles.kbd}>{k}</kbd>
                        </span>
                      ))}
                    </dd>
                  </div>
                ))}
              </dl>
            </section>
          ))}
        </div>
      </div>
    </div>
  );
}
