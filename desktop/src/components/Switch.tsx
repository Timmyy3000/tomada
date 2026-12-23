import styles from "./Switch.module.css";

/** On or off, at once. `label` is what it switches; its state is said by itself. */
export function Switch({ label, checked, onChange, disabled, title }: { label: string; checked: boolean; onChange: (on: boolean) => void; disabled?: boolean | undefined; title?: string | undefined }) {
  return (
    <button type="button" role="switch" aria-checked={checked} aria-label={label} title={title} disabled={disabled} className={styles.switch} onClick={() => onChange(!checked)}>
      <span className={styles.knob} aria-hidden />
    </button>
  );
}
