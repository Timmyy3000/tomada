import { createContext, useCallback, useContext, useRef, useState, type ComponentProps, type HTMLAttributes, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Ellipsis, Eye, EyeOff, Lock, LockOpen, Minus, Plus } from "lucide-react";
import { create } from "zustand";
import { useHeaderSlots } from "../../app/layout/headerSlots";
import { useLayout } from "../../app/layout/store";
import { Button, IconButton } from "../../components/Button";
import { Menu } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { Section } from "../../components/Section";
import { framesText } from "../../domain/time";
import type { Clip, Frames, Id, Project } from "../../domain/types";
import { usePoster } from "../media/posters";
import { timelineCommands } from "../timeline/commands";
import styles from "./parts.module.css";

/** 0:57.30, to a hundredth: every frame says another time. */
export function clock(f: Frames, fps: number): string {
  const all = Math.round((Math.max(0, f) / fps) * 100);
  return `${Math.floor(all / 6000)}:${((all % 6000) / 100).toFixed(2).padStart(5, "0")}`;
}
/** 0:57.3, as a head says when something is on. */
export function tenths(f: Frames, fps: number): string {
  const all = Math.round((Math.max(0, f) / fps) * 10);
  return `${Math.floor(all / 600)}:${((all % 600) / 10).toFixed(1).padStart(4, "0")}`;
}
export const seconds = (f: Frames, fps: number) => `${(f / fps).toFixed(2)} s`;

/** Separates or links what is selected, from a button that goes with it: its clip then has the focus, where the timeline's keys work. */
export async function pairFrom(button: HTMLElement, clip: Id) {
  await timelineCommands.pair?.();
  if (!button.isConnected) document.querySelector<HTMLElement>(`[data-clip-id="${CSS.escape(clip)}"]`)?.focus({ preventScroll: true });
}

/** What is selected: its picture or icon, its name, what it is and when, and at the right what is done to all of it. */
export function Head({ picture, name, detail, more, children }: { picture: ReactNode; name: string; detail: string; /** Said on pointing at `detail`. */ more?: string; children?: ReactNode }) {
  return (
    <header className={styles.header}>
      <span className={styles.picture} aria-hidden>
        {picture}
      </span>
      <div className={styles.title}>
        <h2 className={`${styles.name} selectable`} title={name}>
          {name}
        </h2>
        <span className={styles.detail} title={more ?? detail}>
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

/** What is done to all of what is selected, in the menu at the panel's top; in the head where the panel has no top of its own. A pick closes it and gives the focus back. */
export function More({ name, children }: { name: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  const top = useHeaderSlots((s) => s.slots.properties);
  const close = useCallback(() => setOpen(false), []);
  const menu = (
    <span ref={box}>
      <Popover
        open={open}
        onClose={close}
        placement="below"
        align="end"
        offset={top ? 34 : 0}
        gap={top ? 3 : undefined}
        label={`More for ${name}`}
        trigger={
          <IconButton label={`More for ${name}`} data-popover-trigger aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen(!open)}>
            <Ellipsis size={17} />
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
          <Menu label={name} className={styles.menu}>
            {children}
          </Menu>
        </div>
      </Popover>
    </span>
  );
  return top ? createPortal(menu, top) : menu;
}

/** The head's eye and lock. */
export function HeadSwitch({ of, on, label, title, disabled, onClick }: { of: "eye" | "lock"; on: boolean | "mixed"; label: string; title?: string; disabled?: boolean; onClick: () => void }) {
  const Icon = of === "eye" ? (on === true ? EyeOff : Eye) : on === true ? Lock : LockOpen;
  return (
    <IconButton label={label} title={title ?? label} aria-pressed={on} aria-disabled={disabled || undefined} onClick={onClick}>
      <Icon size={16} />
    </IconButton>
  );
}

/** The few things that change most, always there. */
export const Main = ({ children }: { children?: ReactNode }) => <div className={styles.main}>{children}</div>;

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

/** A number that is only read, in the box of one that is typed. */
export function Value({ unit, wide, children, ...rest }: HTMLAttributes<HTMLSpanElement> & { unit?: string; /** As a list's field, all of the row. */ wide?: boolean }) {
  return (
    <span {...rest} className={wide ? styles.wide : styles.value}>
      <span>{children}</span>
      {unit && <span className={styles.unit}> {unit}</span>}
    </span>
  );
}
export const Seconds = ({ frames, fps, ...rest }: HTMLAttributes<HTMLSpanElement> & { frames: Frames; fps: number }) => (
  <Value unit="s" title={framesText(frames)} {...rest}>
    {(frames / fps).toFixed(2)}
  </Value>
);

/** Start and End, a frame at a time. */
export function Edges({ start, end, fps, disabled, onTrim }: { start: Frames; end: Frames; fps: number; disabled: boolean; onTrim: (edge: "start" | "end", by: number) => void }) {
  return (["start", "end"] as const).map((edge) => {
    const label = edge === "start" ? "Start" : "End";
    return (
      <Fact key={edge} label={label}>
        <IconButton label={`${label} −1 frame`} disabled={disabled} onClick={() => onTrim(edge, -1)}>
          <Minus size={14} />
        </IconButton>
        <IconButton label={`${label} +1 frame`} disabled={disabled} onClick={() => onTrim(edge, 1)}>
          <Plus size={14} />
        </IconButton>
        <Value>{clock(edge === "start" ? start : end, fps)}</Value>
      </Fact>
    );
  });
}

/** When something is on, and what else there is to say of it. */
export function Times({ children, ...edges }: ComponentProps<typeof Edges> & { children?: ReactNode }) {
  return (
    <Facts>
      <Edges {...edges} />
      <Fact label="Length">
        <Seconds frames={edges.end - edges.start} fps={edges.fps} data-testid="clip-duration" />
      </Fact>
      {children}
    </Facts>
  );
}

export const Items = ({ label, children }: { label: string; children: ReactNode }) => (
  <ul className={styles.items} aria-label={label}>
    {children}
  </ul>
);
/** A line of a list; with `onClick` it selects what it names. */
export function Item({ icon, name, detail, now, onClick }: { icon?: ReactNode; name: string; detail?: ReactNode; /** It is what the playhead is on. */ now?: boolean; onClick?: () => void }) {
  const line = (
    <>
      {icon && <span className={styles.itemIcon}>{icon}</span>}
      <span className={styles.itemName}>{name}</span>
      {detail !== undefined && <span className={now ? styles.now : styles.dim}>{detail}</span>}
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
export function Why({ children, warns, onUnlock }: { children: string | null | undefined; /** Something is to be put right. */ warns?: boolean; onUnlock?: (() => void) | undefined }) {
  if (!children) return null;
  if (!onUnlock) return <p className={styles.why} data-warns={warns || undefined}>{children}</p>;
  return (
    <p className={styles.unlock}>
      <span>{children}</span>
      <Button onClick={onUnlock}>Unlock</Button>
    </p>
  );
}

/** All that a lock holds, dimmed as one. */
export const Held = ({ by, children }: { by: unknown; children: ReactNode }) => <div className={by ? `${styles.held} ${styles.locked}` : styles.held}>{children}</div>;
