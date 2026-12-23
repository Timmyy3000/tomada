import type { ReactNode } from "react";
import { useNewer } from "./updates";
import styles from "./SettingsDialog.module.css";

/** The gear that opens Settings, with a dot while a newer version of Tomada is out. */
export function Gear({ children }: { children: ReactNode }) {
  const newer = useNewer();
  return (
    <span className={styles.gear}>
      {children}
      {newer && <span className={styles.newer} aria-hidden />}
    </span>
  );
}

/** What the gear is called, and says on being pointed at. */
export const useGearLabel = (): string => (useNewer() ? "Settings, a new version is out" : "Settings");
