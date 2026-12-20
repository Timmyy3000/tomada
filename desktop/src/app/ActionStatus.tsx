import { useEffect, useState } from "react";
import { Popover } from "../components/Popover";
import { useEditor, useEditorApi } from "../state/store";
import styles from "./ActionStatus.module.css";

/** How long a status stays before it fades, and how long the fade takes. */
export const STATUS_MS = 5000;
export const FADE_MS = 180;

/**
 * The editor's one transient action status (decision 0037): what the last
 * edit did, or why it was refused, for manual, shortcut, Agent and external
 * edits alike. It sits in the top bar immediately after History and fades
 * toward it. It never moves the other toolbar controls: the spacer after it
 * absorbs its width. It stays while the pointer or focus is on it, or while
 * its Details are open.
 */
export function ActionStatus() {
  const api = useEditorApi();
  const toast = useEditor((s) => s.toast);
  const [held, setHeld] = useState(false);
  const [details, setDetails] = useState(false);
  const [leaving, setLeaving] = useState(false);

  // A new status starts fresh.
  useEffect(() => {
    setDetails(false);
    setLeaving(false);
  }, [toast?.id]);

  useEffect(() => {
    if (!toast || held || details) return;
    if (leaving) {
      const t = setTimeout(() => api.getState().dismissToast(), FADE_MS);
      return () => clearTimeout(t);
    }
    const t = setTimeout(() => setLeaving(true), STATUS_MS);
    return () => clearTimeout(t);
  }, [toast, held, details, leaving, api]);

  if (!toast) return <span className={styles.slot} role="status" aria-live="polite" />;
  const s = api.getState();
  return (
    <span
      className={styles.slot}
      role="status"
      aria-live="polite"
      data-testid="action-status"
      onPointerEnter={() => {
        setHeld(true);
        setLeaving(false);
      }}
      onPointerLeave={() => setHeld(false)}
      onFocus={() => {
        setHeld(true);
        setLeaving(false);
      }}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setHeld(false);
      }}
    >
      <span key={toast.id} className={styles.status} data-leaving={leaving || undefined}>
        <span className={styles.text} title={toast.text}>
          {toast.text}
        </span>
        {toast.undoable && (
          <button type="button" className={styles.action} onClick={() => void s.undo().then((done) => done && s.dismissToast())} title="Undo (Ctrl+Z)">
            Undo
          </button>
        )}
        {toast.detail && (
          <Popover
            open={details}
            onClose={() => setDetails(false)}
            placement="below"
            label="Details from the engine"
            trigger={
              <button type="button" className={styles.action} aria-expanded={details} aria-haspopup="dialog" data-popover-trigger onClick={() => setDetails(!details)}>
                Details
              </button>
            }
          >
            <div className={styles.details}>
              <p className={styles.plain}>{toast.text}</p>
              <p className={styles.detailsLabel}>The engine said:</p>
              <p className={styles.raw}>{toast.detail}</p>
            </div>
          </Popover>
        )}
      </span>
    </span>
  );
}
