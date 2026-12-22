import { IconButton } from "./Button";
import styles from "./KeyDiamond.module.css";

/**
 * A property's keyframe mark. Filled: a key at the playhead. Outlined in accent: animated, no key here. Grey: can be
 * animated. Without `onClick` it only says so.
 */
export function KeyDiamond({ label, title, state, disabled, onClick }: { label: string; title?: string | undefined; state?: "animated" | "on" | undefined; disabled?: boolean; onClick?: () => void }) {
  const shape = <span aria-hidden className={styles.shape} />;
  return onClick ? (
    <IconButton label={label} title={title} className={styles.key} data-state={state} disabled={disabled} onClick={onClick}>
      {shape}
    </IconButton>
  ) : (
    <span role="img" aria-label={label} title={title} className={styles.key} data-state={state}>
      {shape}
    </span>
  );
}
