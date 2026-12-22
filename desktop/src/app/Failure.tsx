import { Component, useContext, useState, type ErrorInfo, type ReactNode } from "react";
import { TriangleAlert } from "lucide-react";
import { Button } from "../components/Button";
import { StoreContext } from "../state/store";
import styles from "./Failure.module.css";

interface CatchProps {
  /** What to show instead. `again` draws the children afresh. */
  fallback: (error: unknown, again: () => void) => ReactNode;
  onError?: () => void;
  children: ReactNode;
}

/** Catches an error in drawing `children`: without this, React takes the whole window down with them. */
class Catch extends Component<CatchProps, { failed: { error: unknown } | null }> {
  override state = { failed: null as { error: unknown } | null };
  static getDerivedStateFromError(error: unknown) {
    return { failed: { error } };
  }
  override componentDidCatch(error: unknown, info: ErrorInfo) {
    console.error("Tomada: drawing failed", error, info.componentStack);
    this.props.onError?.();
  }
  override render() {
    return this.state.failed ? this.props.fallback(this.state.failed.error, () => this.setState({ failed: null })) : this.props.children;
  }
}

function Reason({ error }: { error: unknown }) {
  return (
    <details className={styles.details}>
      <summary>Details</summary>
      <p className="selectable">{error instanceof Error ? error.message : String(error)}</p>
    </details>
  );
}

/** What is true of the person's work: the engine writes each edit as it is made; the demo keeps none. */
function useWorkIsSafe(): string {
  const store = useContext(StoreContext);
  return store?.getState().client.mode === "demo" ? "Demo projects aren't saved." : "Your edits are saved.";
}

/** One panel, on its own: when it fails the others go on, and it says so in its place. */
export function PanelBoundary({ name, dark = false, children }: { name: string; dark?: boolean; children: ReactNode }) {
  return <Catch fallback={(error, again) => <PanelFailed name={name} dark={dark} error={error} again={again} />}>{children}</Catch>;
}

function PanelFailed({ name, dark, error, again }: { name: string; dark: boolean; error: unknown; again: () => void }) {
  const safe = useWorkIsSafe();
  return (
    <div className={styles.panel} role="alert" data-dark={dark || undefined} data-panel-failed={name}>
      <TriangleAlert size={20} aria-hidden />
      <strong>{name} stopped working</strong>
      <span>{safe} The rest of Tomada goes on.</span>
      <Button compact onClick={again}>
        Show it again
      </Button>
      <Reason error={error} />
    </div>
  );
}

/** Everything shown: when that fails, a screen that brings the project back instead of a blank window. */
export function ScreenBoundary({ children }: { children: ReactNode }) {
  const store = useContext(StoreContext)!;
  return (
    <Catch
      // Nothing may go on playing behind it.
      onError={() => store.setState({ playing: false })}
      fallback={(error, again) => <ScreenFailed error={error} again={again} />}
    >
      {children}
    </Catch>
  );
}

function ScreenFailed({ error, again }: { error: unknown; again: () => void }) {
  const store = useContext(StoreContext)!;
  const safe = useWorkIsSafe();
  const [busy, setBusy] = useState(false);
  const { screen, project } = store.getState();
  const open = screen === "editor" && project;
  const back = async () => {
    setBusy(true);
    // Read afresh and shown as when it is opened: whatever state it failed in is left behind.
    if (open) await store.getState().reopen();
    setBusy(false);
    again();
  };
  const home = () => {
    store.getState().goHome();
    again();
  };
  return (
    <main className={styles.screen}>
      <div className={styles.card} role="alert">
        <h1 className={styles.title}>Tomada ran into a problem</h1>
        <p className={styles.text}>
          {open ? `Something went wrong while showing ${project.name}. ${safe}` : "Something went wrong while showing your projects. Nothing in them has changed."}
        </p>
        <div className={styles.actions}>
          <Button variant="primary" disabled={busy} autoFocus onClick={() => void back()}>
            {open ? (busy ? "Opening…" : "Bring the project back") : "Try again"}
          </Button>
          {open && (
            <Button disabled={busy} onClick={home}>
              Go to projects
            </Button>
          )}
        </div>
        <Reason error={error} />
      </div>
    </main>
  );
}

/** Around the app itself, where there is no project to bring back by name: it starts again. */
export function AppBoundary({ children, restart = () => location.reload() }: { children: ReactNode; restart?: () => void }) {
  return (
    <Catch
      fallback={(error) => (
        <main className={styles.screen}>
          <div className={styles.card} role="alert">
            <h1 className={styles.title}>Tomada ran into a problem</h1>
            <p className={styles.text}>Your edits are saved. Start again to go on where you were.</p>
            <div className={styles.actions}>
              <Button variant="primary" autoFocus onClick={restart}>
                Start again
              </Button>
            </div>
            <Reason error={error} />
          </div>
        </main>
      )}
    >
      {children}
    </Catch>
  );
}
