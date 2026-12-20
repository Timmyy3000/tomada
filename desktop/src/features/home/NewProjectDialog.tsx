import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { CircleAlert, Folder } from "lucide-react";
import { Button } from "../../components/Button";
import styles from "./NewProjectDialog.module.css";

const FOCUSABLE = 'button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** 2A: name a new project. Errors stay inline and keep what was typed. */
export function NewProjectDialog({
  folder,
  demo,
  onCreate,
  onClose,
}: {
  folder: string;
  demo: boolean;
  onCreate: (name: string) => Promise<void>;
  onClose: () => void;
}) {
  const [name, setName] = useState("Untitled project");
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const boxRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const titleId = useId();
  const errorId = useId();
  const savesId = useId();

  useEffect(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }, []);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (pending) return;
    const trimmed = name.trim();
    if (!trimmed) {
      setError("Enter a project name.");
      inputRef.current?.focus();
      return;
    }
    setPending(true);
    setError(null);
    try {
      await onCreate(trimmed);
    } catch (err) {
      setError((err as Error).message || "The project couldn't be created.");
      setPending(false);
      inputRef.current?.focus();
    }
  };

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      e.preventDefault();
      onClose();
      return;
    }
    if (e.key !== "Tab" || !boxRef.current) return;
    const nodes = Array.from(boxRef.current.querySelectorAll<HTMLElement>(FOCUSABLE));
    const first = nodes[0];
    const last = nodes[nodes.length - 1];
    if (!first || !last) return;
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  };

  const fileName = `${name.trim() || "Untitled project"}.toma`;

  return (
    <div className={styles.scrim} onMouseDown={(e) => e.target === e.currentTarget && !pending && onClose()}>
      <div ref={boxRef} className={styles.box} role="dialog" aria-modal="true" aria-labelledby={titleId} onKeyDown={onKeyDown}>
        <form onSubmit={submit} className={styles.form} noValidate>
          <h2 id={titleId} className={styles.title}>
            New project
          </h2>
          <div className={styles.field}>
            <label htmlFor={`${titleId}-name`} className={styles.label}>
              Project name
            </label>
            <input
              id={`${titleId}-name`}
              ref={inputRef}
              className={styles.input}
              value={name}
              onChange={(e) => {
                setName(e.currentTarget.value);
                if (error) setError(null);
              }}
              aria-invalid={error ? true : undefined}
              aria-describedby={error ? `${errorId} ${savesId}` : savesId}
              autoComplete="off"
              spellCheck={false}
            />
            {error && (
              <p id={errorId} className={styles.error} role="alert">
                <CircleAlert size={16} aria-hidden /> {error}
              </p>
            )}
          </div>
          <div className={styles.field}>
            <span className={styles.label} id={`${titleId}-folder`}>
              Folder
            </span>
            <div className={styles.folderRow} aria-labelledby={`${titleId}-folder`} role="group">
              <Folder size={16} aria-hidden />
              <span className={styles.folderPath} title={folder}>{folder}</span>
              <Button
                compact
                variant="quiet"
                disabled
                title={demo ? "Choosing a folder needs the Tomada desktop app. Demo projects stay in memory." : "Choosing a folder isn't connected yet."}
              >
                Change…
              </Button>
            </div>
            <p id={savesId} className={styles.saves}>
              Saves as {fileName}
              {demo && " (demo mode keeps it in memory, nothing is written to disk)"}
            </p>
          </div>
          <div className={styles.actions}>
            <Button onClick={onClose} disabled={pending}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" disabled={pending}>
              {pending ? "Creating…" : "Create"}
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}
