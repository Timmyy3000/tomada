import { useLayoutEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import styles from "./PointerReadout.module.css";

/** How far from the pointer, and from the window's edges. */
const OFF = 18;
const EDGE = 8;

/**
 * The one readout of a drag, by the pointer (client x, y): what it is now, and in `detail` by how much. Right of and
 * below the pointer, or on its other side where there is no room. `warn` when letting go here would do nothing.
 */
export function PointerReadout({ x, y, detail, warn, children }: { x: number; y: number; detail?: ReactNode; warn?: boolean; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current!;
    const put = (at: number, size: number, room: number) => Math.max(EDGE, at + OFF + size > room - EDGE ? at - OFF - size : at + OFF);
    el.style.transform = `translate(${put(x, el.offsetWidth, window.innerWidth)}px, ${put(y, el.offsetHeight, window.innerHeight)}px)`;
  });
  return createPortal(
    <div ref={ref} role="status" className={styles.readout} data-warn={warn || undefined}>
      {children}
      {detail && <span className={styles.detail}>{detail}</span>}
    </div>,
    document.body,
  );
}
