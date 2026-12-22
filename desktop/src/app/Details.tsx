import { useId, useState, type ReactNode } from "react";
import { Button } from "../components/Button";
import styles from "./Failure.module.css";

/** The program's own words, for whoever asks: a button that stands with the others, and what it opens under the message. */
export function useDetails(error: unknown): { button: ReactNode; words: ReactNode } {
  const [open, setOpen] = useState(false);
  const id = useId();
  if (error === undefined) return { button: null, words: null };
  return {
    button: (
      <Button variant="quiet" aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => setOpen(!open)}>
        Details
      </Button>
    ),
    words: open && (
      <p id={id} className={`${styles.details} selectable`}>
        {error instanceof Error ? error.message : String(error)}
      </p>
    ),
  };
}
