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
  const projectId = useEditor((s) => s.project?.id);
  // An export that can be cancelled keeps its Cancel while another status (an edit's) covers its own (L15).
  const exportCancel = useEditor((s) => s.exporting && !!s.client.backgroundExport);
  const progress = useEditor((s) => s.exportProgress);
  const [held, setHeld] = useState(false);
  const [details, setDetails] = useState(false);
  const [leaving, setLeaving] = useState(false);

  // A new status starts fresh.
  useEffect(() => {
    setDetails(false);
    setLeaving(false);
    // Undo removes the status under the pointer, so no pointerleave ever un-holds it.
    if (!toast) setHeld(false);
  }, [toast?.id]);

  useEffect(() => {
    // Work in progress (an export) stays until its result replaces it.
    if (!toast || toast.startedAt !== undefined || held || details) return;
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
        {toast.startedAt !== undefined && progress && (
          // Hidden from screen readers like the time: the live region would read it out up to ten times a second.
          <span className={styles.elapsed} aria-hidden data-testid="export-progress">
            {progress.stage ? `${progress.stage[0]!.toUpperCase()}${progress.stage.slice(1)} · ` : ""}
            {progress.percent}% ·
          </span>
        )}
        {toast.startedAt !== undefined && <Elapsed since={toast.startedAt} />}
        {toast.cancellable && (
          <button type="button" className={styles.action} onClick={() => s.cancelExport()} title="Stop the export. Nothing is saved.">
            Cancel
          </button>
        )}
        {toast.undoable && toast.projectId === projectId && (
          <button type="button" className={styles.action} onClick={() => void s.undo().then((done) => done && s.dismissToast())} title="Undo (Ctrl+Z)">
            Undo
          </button>
        )}
        {toast.detail && (
          <Popover
            open={details}
            onClose={() => setDetails(false)}
            placement="below"
            label={toast.detailLabel ? "Details" : "Details from the engine"}
            trigger={
              <button type="button" className={styles.action} aria-expanded={details} aria-haspopup="dialog" data-popover-trigger onClick={() => setDetails(!details)}>
                Details
              </button>
            }
          >
            <div className={styles.details}>
              <p className={styles.plain}>{toast.text}</p>
              <p className={styles.detailsLabel}>{toast.detailLabel ?? "The engine said:"}</p>
              <p className={styles.raw}>{toast.detail}</p>
            </div>
          </Popover>
        )}
        {exportCancel && !toast.cancellable && (
          <button type="button" className={styles.action} onClick={() => s.cancelExport()} title="Stop the export. Nothing is saved.">
            Cancel export
          </button>
        )}
      </span>
    </span>
  );
}

/** "0:07" since `since`, updated each second. Hidden from screen readers so the live region isn't re-announced every second. */
function Elapsed({ since }: { since: number }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);
  const sec = Math.max(0, Math.floor((now - since) / 1000));
  return (
    <span className={styles.elapsed} aria-hidden>
      {Math.floor(sec / 60)}:{String(sec % 60).padStart(2, "0")}
    </span>
  );
}
