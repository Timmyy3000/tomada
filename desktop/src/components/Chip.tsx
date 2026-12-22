import type { HTMLAttributes, ReactNode } from "react";
import { X } from "lucide-react";
import { IconButton } from "./Button";
import styles from "./Chip.module.css";

/** Something named in passing: what the agent is asked about, a file. `quiet` when it isn't chosen, only told. */
export function Chip({ icon, quiet, onRemove, removeLabel = "Remove", children, ...rest }: HTMLAttributes<HTMLSpanElement> & { icon?: ReactNode; quiet?: boolean; onRemove?: () => void; removeLabel?: string }) {
  return (
    <span {...rest} className={styles.chip} data-quiet={quiet || undefined}>
      {icon}
      <span className={styles.text}>{children}</span>
      {onRemove && (
        <IconButton label={removeLabel} className={styles.remove} onClick={onRemove}>
          <X size={13} />
        </IconButton>
      )}
    </span>
  );
}
