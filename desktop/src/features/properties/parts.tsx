import { create } from "zustand";
import { useLayout } from "../../app/layout/store";
import { createContext, useCallback, useContext, useRef, useState, type ComponentProps, type ReactNode } from "react";
import { Ellipsis, Minus, Plus } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Menu } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { Section } from "../../components/Section";
import type { Clip, Frames, Project } from "../../domain/types";
import { usePoster } from "../media/posters";
import styles from "./parts.module.css";

/** 0:57.30, to a hundredth: every frame says another time. */
export function clock(f: Frames, fps: number): string {
  const all = Math.round((Math.max(0, f) / fps) * 100);
  return `${Math.floor(all / 6000)}:${((all % 6000) / 100).toFixed(2).padStart(5, "0")}`;
}
export const seconds = (f: Frames, fps: number) => `${(f / fps).toFixed(2)} s`;

/** What is selected: its picture or icon, its name, what it is and when, and at the right what is done to all of it. */
export function Head({ picture, name, detail, children }: { picture: ReactNode; name: string; detail: string; children?: ReactNode }) {
  return (
    <header className={styles.header}>
      <span className={styles.picture} aria-hidden>
        {picture}
      </span>
      <div className={styles.title}>
        <h2 className={`${styles.name} selectable`} title={name}>
          {name}
        </h2>
        <span className={styles.detail} title={detail}>
          {detail}
        </span>
      </div>
      <div className={styles.tools}>{children}</div>
    </header>
  );
}

export function Poster({ project, assetId, icon }: { project: Project; assetId: Clip["assetId"]; icon?: ReactNode }) {
  const poster = usePoster(project.media.find((m) => m.id === assetId));
  return poster.state === "ready" ? <img src={poster.url} alt="" /> : icon;
}

/** The head's menu, of MenuItems. A pick closes it and gives the focus back. */
export function More({ name, children }: { name: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  const close = useCallback(() => setOpen(false), []);
  return (
    <span ref={box}>
      <Popover
        open={open}
        onClose={close}
        placement="below"
        align="end"
        label={`More for ${name}`}
        trigger={
          <IconButton label={`More for ${name}`} data-popover-trigger aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
            <Ellipsis size={16} />
          </IconButton>
        }
      >
        <div
          onClick={(e) => {
            if (!(e.target as Element).closest('[role="menuitem"]:not([aria-disabled])')) return;
            close();
            box.current?.querySelector<HTMLElement>("[data-popover-trigger]")?.focus();
          }}
        >
          <Menu label={name}>{children}</Menu>
        </div>
      </Popover>
    </span>
  );
}

/** The few things that change most, always there. */
export const Main = ({ children }: { children: ReactNode }) => <div className={styles.main}>{children}</div>;

/** The one section that is open. PropertiesPanel keeps it for each kind of selection, so the next clip opens as this one was left. */
export const OpenSection = createContext<{ open: string | null; setOpen: (id: string | null) => void }>({ open: null, setOpen: () => {} });

/** A section asked for from another panel. PropertiesPanel opens it for what is selected, and forgets it. */
export const useAskedSection = create<{ id: string | null }>()(() => ({ id: null }));
/** Brings Properties to the front with this section open. */
export function showInProperties(id: string) {
  useAskedSection.setState({ id });
  useLayout.getState().focusPanel("properties");
}

/** Everything else: a line that says its state and opens in place, closing the one that was open. */
export function Fold({ id, ...section }: { id: string } & Omit<ComponentProps<typeof Section>, "open" | "onToggle">) {
  const { open, setOpen } = useContext(OpenSection);
  return (
    <div className={styles.fold}>
      <Section {...section} open={open === id} onToggle={() => setOpen(open === id ? null : id)} />
    </div>
  );
}

/** What is only read, in a <dl>. */
export function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className={styles.fact}>
      <dt>{label}</dt>
      <dd className="selectable">{children}</dd>
    </div>
  );
}
export const Facts = ({ children }: { children: ReactNode }) => <dl className={styles.list}>{children}</dl>;

/** Start, End and Length, the first two a frame at a time. */
export function Times({ start, end, fps, disabled, onTrim }: { start: Frames; end: Frames; fps: number; disabled: boolean; onTrim: (edge: "start" | "end", by: number) => void }) {
  return (
    <Facts>
      {(["start", "end"] as const).map((edge) => {
        const label = edge === "start" ? "Start" : "End";
        return (
          <Fact key={edge} label={label}>
            <IconButton label={`${label} −1 frame`} disabled={disabled} onClick={() => onTrim(edge, -1)}>
              <Minus size={14} />
            </IconButton>
            <IconButton label={`${label} +1 frame`} disabled={disabled} onClick={() => onTrim(edge, 1)}>
              <Plus size={14} />
            </IconButton>
            <span className={styles.time}>{clock(edge === "start" ? start : end, fps)}</span>
          </Fact>
        );
      })}
      <Fact label="Length">
        <span className={styles.time} data-testid="clip-duration">
          {seconds(end - start, fps)}
        </span>
      </Fact>
    </Facts>
  );
}

export const Items = ({ label, children }: { label: string; children: ReactNode }) => (
  <ul className={styles.items} aria-label={label}>
    {children}
  </ul>
);
/** A line of a list; with `onClick` it selects what it names. */
export function Item({ icon, name, detail, onClick }: { icon?: ReactNode; name: string; detail?: ReactNode; onClick?: () => void }) {
  const line = (
    <>
      {icon}
      <span className={styles.itemName}>{name}</span>
      {detail !== undefined && <span className={styles.dim}>{detail}</span>}
    </>
  );
  return (
    <li>
      {onClick ? (
        <button type="button" className={styles.item} title={name} onClick={onClick}>
          {line}
        </button>
      ) : (
        <div className={styles.item}>{line}</div>
      )}
    </li>
  );
}

/** Why something can't change here. */
export function Why({ children, onUnlock }: { children: string | null | undefined; onUnlock?: (() => void) | undefined }) {
  if (!children) return null;
  return (
    <p className={styles.why}>
      <span>{children}</span>
      {onUnlock && <Button onClick={onUnlock}>Unlock</Button>}
    </p>
  );
}
