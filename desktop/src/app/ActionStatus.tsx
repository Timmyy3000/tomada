import { useEffect, useState, type ReactNode } from "react";
import { Popover } from "../components/Popover";
import type { ExportProgress } from "../adapter/client";
import { keyLabel } from "../platform";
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
  const projectId = useEditor((s) => s.project?.id);
  // The export's own card says how it goes, and how it went; here it is said once that is closed.
  const card = useEditor((s) => s.exportOpen);
  const toast = useEditor((s) => (s.exportOpen && s.toast && s.toast.from === s.project?.id && (s.toast.startedAt !== undefined || s.toast.outcome) ? null : s.toast));
  // Work that can be cancelled keeps its Cancel while another status (an edit's) covers its own (L15).
  const { copying, footage, cancellable, progress, cancel, cancelTitle } = useWork();
  const workCancel = cancellable && !card;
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
    // Something to decide on, or an export that failed while another project was open, which nothing else says: it stays long enough for that.
    const t = setTimeout(() => setLeaving(true), toast.version || (toast.outcome === "failed" && toast.from !== projectId) ? 3 * STATUS_MS : STATUS_MS);
    return () => clearTimeout(t);
  }, [toast, held, details, leaving, api, projectId]);

  const bar = <WorkBar />;
  if (!toast)
    return (
      <>
        <span className={styles.slot} role="status" aria-live="polite" />
        {bar}
      </>
    );
  const s = api.getState();
  return (
    <>
      <span
        className={styles.slot}
        role="status"
        aria-live="polite"
        data-testid="action-status"
        data-work={workCancel || toast.startedAt !== undefined || undefined}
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
          {toast.startedAt !== undefined ? (
            <>
              <GivesWay first>
                <span className={styles.text} title={toast.text} data-working>
                  {footage === null ? toast.text : "Copying"}
                </span>
              </GivesWay>
              {/* How far it is stays where there is room for nothing else. */}
              {footage !== null && <span className={styles.percent}>{toast.text.replace(/^Copying /, "")}</span>}
            </>
          ) : (
            <span className={styles.text} title={toast.text} style={{ minWidth: readable(toast.text) }}>
              {toast.text}
            </span>
          )}
          {toast.startedAt !== undefined && progress && <ProgressText progress={progress} then=" ·" gives />}
          {toast.startedAt !== undefined && footage === null && <Elapsed since={toast.startedAt} />}
          {toast.cancellable && (
            <button type="button" className={styles.action} onClick={cancel} title={cancelTitle}>
              Cancel
            </button>
          )}
          {toast.undoable && toast.projectId === projectId && (
            <button type="button" className={styles.action} onClick={() => void s.undo().then((done) => done && s.dismissToast())} title={`Undo (${keyLabel("Ctrl+Z")})`}>
              Undo
            </button>
          )}
          {toast.version && toast.projectId === projectId && (
            <button type="button" className={styles.action} onClick={() => void s.openVersion(toast.version!)}>
              Open it
            </button>
          )}
          {toast.offer && toast.projectId === projectId && (
            <button type="button" className={styles.action} onClick={() => toast.offer === "hearFilm" ? s.setHearFilm(true) : void (toast.offer === "redo" ? s.redo() : s.bringBack(true)).then((done) => done && toast.offer === "redo" && s.dismissToast())} title={toast.offer === "hearFilm" ? "What the film plays at this place, with the voice and the music" : toast.offer === "redo" ? `Redo (${keyLabel("Ctrl+Shift+Z")})` : "Your change stays, and what you undid before it comes back"}>
              {toast.offer === "hearFilm" ? "Hear the film" : toast.offer === "redo" ? "Redo" : "Bring back what you undid"}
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
          {workCancel && !toast.cancellable && progress && <ProgressText progress={progress} gives />}
          {workCancel && !toast.cancellable && (
            <button type="button" className={styles.action} onClick={cancel} title={cancelTitle}>
              {copying ? "Cancel copy" : "Cancel export"}
            </button>
          )}
        </span>
      </span>
      {bar}
    </>
  );
}

/** One line of words that goes when the bar has no room for it: the `first` before any other, `whole` rather than cut. */
export function GivesWay({ first, whole, children }: { first?: true; whole?: true; children: ReactNode }) {
  return (
    <span className={styles.gives} data-first={first}>
      <span className={styles.line} data-whole={whole}>
        {children}
      </span>
    </span>
  );
}

/** Words over two lines get no narrower than this, which a short one doesn't fill. */
const readable = (text: string) => `min(68px, ${text.length * 0.8}ch)`;

/** What runs in the background: a video export or an Editable project copy (20), of whichever project it's from. */
export function useWork() {
  const api = useEditorApi();
  const copying = useEditor((s) => s.projectCopy?.status === "running");
  // It says itself how far it is, in bytes.
  const footage = useEditor((s) => s.footage?.percent ?? null);
  const cancellable = useEditor((s) => (s.exporting ? !!s.client.backgroundExport : s.projectCopy?.status === "running" || s.footage !== null));
  const progress = useEditor((s) => (s.projectCopy?.status === "running" ? s.projectCopy.progress : s.exportProgress));
  return {
    copying: copying || footage !== null,
    footage,
    cancellable,
    progress,
    cancel: () => (copying ? api.getState().cancelProjectCopy() : footage !== null ? api.getState().cancelFootage() : api.getState().cancelExport()),
    cancelTitle: footage !== null ? "Stop copying. Nothing is brought in." : copying ? "Stop the copy. Nothing is saved." : "Stop the export. Nothing is saved.",
  };
}

/** Its percent as a value screen readers can ask for, outside any live region so it isn't read out as it changes. */
export function WorkBar() {
  const { copying, footage, ...work } = useWork();
  const progress = footage === null ? work.progress : { percent: Math.round(footage), stage: "" };
  return progress ? (
    <span
      role="progressbar"
      aria-label={footage !== null ? "Files for scenes" : copying ? "Editable copy" : "Export"}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={progress.percent}
      aria-valuetext={`${progress.percent}%${progress.stage ? `, ${progress.stage}` : ""}`}
      className="visually-hidden"
    />
  ) : null;
}

/**
 * "Drawing frames · 42%", hidden from screen readers like the time (the progressbar carries it).
 * `gives`: in the top bar, where the stage goes when room is short (L17), so the status stays on one line.
 */
export function ProgressText({ progress, then = "", gives }: { progress: ExportProgress; then?: string; gives?: true }) {
  const stage = progress.stage && <span className={styles.stage}>{`${progress.stage[0]!.toUpperCase()}${progress.stage.slice(1)} · `}</span>;
  return (
    <span className={styles.progress} aria-hidden data-testid="export-progress">
      {gives && stage ? <GivesWay>{stage}</GivesWay> : stage}
      <span className={styles.percent}>
        {progress.percent}%{then}
      </span>
    </span>
  );
}

/** "0:07" (or "1:02:03") since `since`, updated each second. Hidden from screen readers so the live region isn't re-announced every second. */
function Elapsed({ since }: { since: number }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);
  const sec = Math.max(0, Math.floor((now - since) / 1000));
  return (
    <span className={styles.elapsed} aria-hidden>
      {sec >= 3600 ? `${Math.floor(sec / 3600)}:${String(Math.floor(sec / 60) % 60).padStart(2, "0")}` : Math.floor(sec / 60)}:{String(sec % 60).padStart(2, "0")}
    </span>
  );
}
