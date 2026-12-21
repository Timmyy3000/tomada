import { TriangleAlert } from "lucide-react";
import { Button } from "../components/Button";
import { useEditor } from "../state/store";
import styles from "./EngineStopped.module.css";

/**
 * Said at once when the app's own engine stops on its own (L16), with one click to start it again, which reopens the
 * project at its head. "Your edits are saved." only when the header says Saved too; the raw reason a restart
 * failed goes under Details.
 */
export function EngineStopped() {
  const engine = useEditor((s) => s.engine);
  const saved = useEditor((s) => s.screen === "editor" && s.saveState.kind === "saved");
  const canRestart = useEditor((s) => s.client.restartEngine !== undefined);
  const restart = useEditor((s) => s.restartEngine);
  if (engine.state === "up") return null;
  const restarting = engine.state === "restarting";
  const error = engine.state === "down" ? engine.error : undefined;
  const stopped = `The engine stopped.${saved ? " Your edits are saved." : ""}${canRestart ? "" : " Restart Tomada to keep editing."}`;
  return (
    <div className={styles.bar} role="alert">
      <TriangleAlert size={16} aria-hidden className={styles.icon} />
      <div className={styles.text}>
        <p>{restarting ? "Restarting engine…" : error !== undefined ? "Couldn't restart the engine." : stopped}</p>
        {error && (
          <details className={styles.details}>
            <summary>Details</summary>
            <p className="selectable">{error}</p>
          </details>
        )}
      </div>
      {canRestart && (
        <Button variant="primary" disabled={restarting} onClick={() => void restart()}>
          {error !== undefined ? "Try again" : "Restart engine"}
        </Button>
      )}
    </div>
  );
}
