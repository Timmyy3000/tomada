import { COMPUTER } from "../platform";
import { Button } from "../components/Button";
import { useDetails } from "./Details";
import styles from "./Failure.module.css";

/** Shown when the desktop app can't start or talk to the local engine. */
export function EngineStartError({ message, onRetry, onDemo }: { message: string; onRetry: () => void; onDemo: () => void }) {
  const { button, words } = useDetails(message);
  return (
    <main className={styles.screen}>
      <div className={styles.card} role="alert">
        <h1 className={styles.title}>Tomada couldn’t start</h1>
        <p className={styles.text}>Its engine didn’t answer. Your projects are safe on this {COMPUTER}.</p>
        {words}
        <div className={styles.actions}>
          {button}
          <Button onClick={onDemo}>Open a demo</Button>
          <Button variant="primary" autoFocus onClick={onRetry}>
            Try again
          </Button>
        </div>
      </div>
    </main>
  );
}
