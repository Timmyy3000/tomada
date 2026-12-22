import { CircleAlert, TriangleAlert } from "lucide-react";
import { Button } from "../components/Button";
import { Notice } from "../components/Notice";
import { useDetails } from "./Details";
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
  const restarting = engine.state === "restarting";
  const error = engine.state === "down" ? engine.error : undefined;
  const details = useDetails(error);
  if (engine.state === "up") return null;
  const safe = saved ? "Your edits are saved. " : "";
  return (
    <Notice
      className={styles.bar}
      role="alert"
      kind={error === undefined ? "warn" : "danger"}
      icon={error === undefined ? <TriangleAlert size={18} strokeWidth={1.8} /> : <CircleAlert size={18} strokeWidth={1.8} />}
      title={restarting ? "Restarting the engine…" : error !== undefined ? "Couldn't restart the engine" : "The engine stopped"}
      actions={
        <>
          {details.button}
          {canRestart && (
            <Button variant="primary" disabled={restarting} onClick={() => void restart()}>
              {error !== undefined ? "Try again" : "Restart engine"}
            </Button>
          )}
        </>
      }
    >
      <p>
        {safe}
        {error !== undefined ? "Close Tomada and open it again if this goes on." : canRestart ? "Editing and playing wait until it runs again." : "Close Tomada and open it again to go on."}
      </p>
      {details.words}
    </Notice>
  );
}
