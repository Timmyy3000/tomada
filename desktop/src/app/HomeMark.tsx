import styles from "./HomeMark.module.css";

/** Tomada's mark, which folds into a house when pointed at or focused, and goes Home. */
export function HomeMark({ onClick }: { onClick: () => void }) {
  return (
    <button type="button" className={styles.home} aria-label="Back to projects" title="Home" onClick={onClick}>
      <svg viewBox="-0.5 -0.5 29 24" width="26" height="21.5" aria-hidden>
        {/* The shapes here too: Safari's engine, which draws the app on a Mac, takes none from a stylesheet. */}
        <path className={styles.roof} d="M6 0L18 0L16.44 5L13.53 5L10.09 16L1 16Z" />
        <path className={styles.walls} d="M15 7L27 7L22 23L10 23Z" />
      </svg>
    </button>
  );
}
