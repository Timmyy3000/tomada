import type { ReactNode } from "react";
import { Minus, Plus } from "lucide-react";
import { IconButton } from "../../components/Button";
import type { Clip, Project } from "../../domain/types";
import { usePoster } from "../media/posters";
import styles from "./PropertiesPanel.module.css";

export function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className={styles.row}>
      <dt>{label}</dt>
      <dd className="selectable">{children}</dd>
    </div>
  );
}

/** A time with − and + for one frame. */
export function Stepper({ label, value, disabled, onStep }: { label: string; value: string; disabled: boolean; onStep: (delta: number) => void }) {
  return (
    <span className={styles.stepper}>
      <IconButton className={styles.step} label={`${label} −1 frame`} disabled={disabled} onClick={() => onStep(-1)}>
        <Minus size={14} />
      </IconButton>
      <span className={styles.tc}>{value}</span>
      <IconButton className={styles.step} label={`${label} +1 frame`} disabled={disabled} onClick={() => onStep(1)}>
        <Plus size={14} />
      </IconButton>
    </span>
  );
}

export function PairThumb({ project, clip }: { project: Project; clip: Clip }) {
  const poster = usePoster(project.media.find((m) => m.id === clip.assetId));
  return <span className={styles.pairThumb}>{poster.state === "ready" && <img src={poster.url} alt="" />}</span>;
}
