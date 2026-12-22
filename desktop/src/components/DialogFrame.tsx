import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { X } from "lucide-react";
import { IconButton } from "./Button";
import { OverlayScroll } from "./OverlayScroll";
import { DIALOG_OPENED } from "./Popover";
import styles from "./DialogFrame.module.css";

const STOPS =
  'button:not(:disabled, [tabindex="-1"]), input:not(:disabled, [type="radio"]), input[type="radio"]:checked:not(:disabled), textarea:not(:disabled), summary, a[href], [tabindex="0"]';

/**
 * A dialog over the whole window: its frame, title and close button, with the buttons at its foot. It keeps the focus
 * and every key to itself, so the editor's own keys don't act behind it, closes on Escape and on a click beside it, and
 * gives the focus back to where it was. Focus starts on `[data-first]`, else on the first control after the close button.
 */
export function DialogFrame({
  title,
  onClose,
  width,
  height,
  actions,
  alert = false,
  foot,
  bare = false,
  outsideCloses = true,
  children,
}: {
  title: string;
  onClose: () => void;
  width: number;
  /** For a dialog whose pages differ in height; else it is as tall as it needs to be. */
  height?: number;
  actions?: ReactNode;
  /** A question to answer: no close button, and read out whole. */
  alert?: boolean;
  /** Under the buttons, when it isn't the usual 20 px. */
  foot?: number;
  /** Without title, close button or padding: the children draw them. */
  bare?: boolean;
  outsideCloses?: boolean;
  children?: ReactNode;
}) {
  const id = useId();
  const box = useRef<HTMLDivElement>(null);
  // Read during the first render, before anything in the dialog takes focus. What is in a menu or popover goes with it, so
  // the focus goes back to what opened that: on nothing, the next key would be the timeline's.
  const [returnTo] = useState(() => {
    const at = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    return (at?.closest('[role="menu"], [role="dialog"]:not([aria-modal])') && document.querySelector<HTMLElement>('[data-popover-trigger][aria-expanded="true"]')) || at;
  });
  const close = useRef(onClose);
  close.current = onClose;
  const stops = () => [...box.current!.querySelectorAll<HTMLElement>(STOPS)].filter((s) => !s.closest("[hidden]"));

  useEffect(() => {
    const el = box.current!;
    if (!el.contains(document.activeElement)) {
      const all = stops();
      (el.querySelector<HTMLElement>("[data-first]") ?? all.find((s) => !s.hasAttribute("data-close")) ?? all[0] ?? el).focus();
    }
    el.dispatchEvent(new Event(DIALOG_OPENED, { bubbles: true }));
    // If focus ever falls to <body>, the editor's window key handlers must still not act behind the dialog.
    const onKey = (e: globalThis.KeyboardEvent) => {
      const t = e.target instanceof Element ? e.target.closest('[role="dialog"], [role="alertdialog"], [role="menu"]') : null;
      if (t) return; // this one's own, or that of a popover or dialog over it
      if ([...document.querySelectorAll('[aria-modal="true"]')].at(-1) !== el) return;
      e.stopPropagation();
      e.preventDefault();
      if (e.key === "Escape") close.current();
      else if (e.key === "Tab") stops()[0]?.focus();
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      if (returnTo?.isConnected && (document.activeElement === document.body || el.contains(document.activeElement))) returnTo.focus();
    };
  }, [returnTo]);

  const onKeyDown = (e: KeyboardEvent) => {
    e.stopPropagation();
    // A popover or another dialog opened from here is drawn elsewhere: its keys come by, and are its own.
    if (!box.current!.contains(e.target as Node)) return;
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
    if (e.key !== "Tab") return;
    const all = stops();
    const i = all.indexOf(document.activeElement as HTMLElement);
    e.preventDefault();
    all[(i + (e.shiftKey ? (i < 0 ? 0 : -1) : 1) + all.length) % all.length]?.focus();
  };

  return createPortal(
    <div className={styles.scrim} onPointerDown={(e) => outsideCloses && e.target === e.currentTarget && onClose()}>
      <div
        ref={box}
        role={alert ? "alertdialog" : "dialog"}
        aria-modal="true"
        {...(bare ? { "aria-label": title } : { "aria-labelledby": `${id}-title` })}
        aria-describedby={alert ? `${id}-body` : undefined}
        tabIndex={-1}
        className={styles.box}
        style={{ width: `min(${width}px, 100%)`, height: height && `min(${height}px, 100%)` }}
        onKeyDown={onKeyDown}
      >
        {bare ? (
          children
        ) : (
          <>
            <div className={styles.head} data-alert={alert || undefined}>
              <h2 id={`${id}-title`} className={styles.title}>
                {title}
              </h2>
              {!alert && (
                <IconButton label="Close" data-close onClick={onClose}>
                  <X size={18} />
                </IconButton>
              )}
            </div>
            <OverlayScroll id={`${id}-body`} className={styles.body} wrapperClassName={styles.scroll}>
              {children}
            </OverlayScroll>
            {actions && <div className={styles.actions} data-alert={alert || undefined} style={foot === undefined ? undefined : { paddingBottom: foot }}>{actions}</div>}
          </>
        )}
      </div>
    </div>,
    document.body,
  );
}
