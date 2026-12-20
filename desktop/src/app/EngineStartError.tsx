import { Button } from "../components/Button";
import styles from "./EngineStartError.module.css";

/** Shown when the desktop app can't start or talk to the local engine. */
export function EngineStartError({ message, onRetry, onDemo }: { message: string; onRetry: () => void; onDemo: () => void }) {
  return (
    <main className={styles.screen}>
      <div className={styles.card} role="alert">
        <h1 className={styles.title}>Tomada couldn't start its engine</h1>
        <p className={`${styles.message} selectable`}>{message}</p>
        <div className={styles.actions}>
          <Button variant="primary" onClick={onRetry}>
            Try again
          </Button>
          <Button onClick={onDemo}>Open demo projects</Button>
        </div>
      </div>
    </main>
  );
}
