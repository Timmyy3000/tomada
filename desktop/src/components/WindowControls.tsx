import { useEffect, useMemo, useState } from "react";
import { Copy, Minus, Square, X } from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { devApp } from "../devApp";
import styles from "./WindowControls.module.css";

/**
 * True only inside the native Tauri host on Windows, the one platform where the
 * window has no system title bar (see src-tauri/tauri.windows.conf.json).
 * The platform comes from the user agent: WebView2 always reports "Windows NT",
 * so this avoids adding the OS plugin (a Rust crate plus a permission) for one check.
 */
export function isNativeWindows(): boolean {
  if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return false;
  return /\bWindows\b/.test(navigator.userAgent);
}

const report = (action: string) => (e: unknown) => console.error(`Window ${action} failed`, e);

/** Minimize, maximize/restore and close for the undecorated Windows window. Renders nothing elsewhere. */
export function WindowControls({ className }: { className?: string | undefined }) {
  const [native] = useState(isNativeWindows);
  return native ? <Controls className={className} /> : null;
}

function Controls({ className }: { className?: string | undefined }) {
  const win = useMemo(() => getCurrentWindow(), []);
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    let alive = true;
    const sync = () =>
      win.isMaximized().then((m) => {
        if (alive) setMaximized(m);
      }, report("state check"));
    void sync();
    const unlisten = win.onResized(() => void sync());
    return () => {
      alive = false;
      void unlisten.then((off) => off(), report("unlisten"));
    };
  }, [win]);

  return (
    <div className={[styles.controls, className].filter(Boolean).join(" ")} role="group" aria-label="Window">
      {devApp && (
        // Styled here, not in the stylesheet: a release drops this branch, style and all. The orange of Dev's icon.
        <span style={{ alignSelf: "center", marginRight: 8, padding: "1px 6px", borderRadius: 4, background: "#c2371f", color: "#fff", fontSize: 11, fontWeight: 600 }} title={`Tomada Dev, engine ${devApp.engine}`}>
          Dev
        </span>
      )}
      <button type="button" className={styles.button} aria-label="Minimize" title="Minimize" onClick={() => void win.minimize().catch(report("minimize"))}>
        <Minus size={15} strokeWidth={1.5} aria-hidden />
      </button>
      <button
        type="button"
        className={styles.button}
        aria-label={maximized ? "Restore" : "Maximize"}
        title={maximized ? "Restore" : "Maximize"}
        onClick={() => void win.toggleMaximize().catch(report("maximize"))}
      >
        {maximized ? <Copy size={13} strokeWidth={1.6} aria-hidden className={styles.restore} /> : <Square size={12} strokeWidth={1.7} aria-hidden />}
      </button>
      <button type="button" className={[styles.button, styles.close].join(" ")} aria-label="Close" title="Close" onClick={() => void win.close().catch(report("close"))}>
        <X size={16} strokeWidth={1.5} aria-hidden />
      </button>
    </div>
  );
}
