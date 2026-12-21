import { TriangleAlert } from "lucide-react";
import { Button } from "../components/Button";
import { useEditor } from "../state/store";
import styles from "./EngineStopped.module.css";

/**
 * Said at once when the app's own engine stops on its own (L16): what happened, that edits so far are kept (the
 * engine writes every commit), and one click to start it again, which reopens the project at its head.
 */
export function EngineStopped() {
  const engine = useEditor((s) => s.engine);
  const canRestart = useEditor((s) => s.client.restartEngine !== undefined);
  const restart = useEditor((s) => s.restartEngine);
  if (engine.state === "up") return null;
  const restarting = engine.state === "restarting";
  const error = engine.state === "down" ? engine.error : undefined;
  return (
    <div className={styles.bar} role="alert">
      <TriangleAlert size={16} aria-hidden className={styles.icon} />
      <p className={styles.text}>
        {restarting
          ? "Starting the engine again…"
          : error
            ? `The engine didn't start again. ${error}`
            : canRestart
              ? "The engine stopped. Your edits up to now are saved."
              : "The engine stopped. Your edits up to now are saved. Restart Tomada to keep editing."}
      </p>
      {canRestart && (
        <Button variant="primary" disabled={restarting} onClick={() => void restart()}>
          {error ? "Try again" : "Restart engine"}
        </Button>
      )}
    </div>
  );
}
