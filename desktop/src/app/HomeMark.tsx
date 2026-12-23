import styles from "./HomeMark.module.css";

/** Tomada's mark, which folds into a house when pointed at or focused, and goes Home. */
export function HomeMark({ onClick }: { onClick: () => void }) {
  return (
    <button type="button" className={styles.home} aria-label="Back to projects" title="Home" onClick={onClick}>
      <svg viewBox="-0.5 -0.5 29 24" width="26" height="21.5" aria-hidden>
        <path className={styles.roof} />
        <path className={styles.walls} />
      </svg>
    </button>
  );
}
