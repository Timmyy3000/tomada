import { useSyncExternalStore } from "react";
import { arm, save, snapshot, subscribe } from "./capture";

/** Debug build only (VITE_PCM_CAPTURE=1): the one-shot capture's controls, over the viewer's corner. */
export default function CaptureControls() {
  const s = useSyncExternalStore(subscribe, snapshot);
  return (
    <div role="group" aria-label="PCM capture (debug build)" style={{ position: "absolute", left: 8, bottom: 8, zIndex: 5, display: "flex", gap: 8, alignItems: "center", padding: "4px 8px", borderRadius: 6, background: "var(--color-surface)", font: "12px/16px var(--font-ui, sans-serif)" }}>
      <strong>Capture</strong>
      <button type="button" onClick={arm} disabled={s.status === "recording" || s.status === "saving"}>
        Arm capture
      </button>
      {s.status === "ready" && (
        <button type="button" onClick={save}>
          Save capture
        </button>
      )}
      <span role="status">{s.message}</span>
    </div>
  );
}
