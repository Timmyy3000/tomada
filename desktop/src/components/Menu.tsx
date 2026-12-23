import type { ButtonHTMLAttributes, KeyboardEvent, ReactNode } from "react";
import { Check } from "lucide-react";
import styles from "./Menu.module.css";

const ITEM = '[role="menuitem"]:not(:disabled), [role="menuitemradio"]:not(:disabled), [role="menuitemcheckbox"]:not(:disabled)';

/** Arrow keys, Home and End move focus between the items of a small menu. */
export function onMenuKeyDown(e: KeyboardEvent<HTMLElement>) {
  if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
  const items = Array.from(e.currentTarget.querySelectorAll<HTMLElement>(ITEM));
  if (items.length === 0) return;
  e.preventDefault();
  const i = items.indexOf(document.activeElement as HTMLElement);
  const next =
    e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 : e.key === "ArrowDown" ? (i + 1) % items.length : (i - 1 + items.length) % items.length;
  items[next]?.focus();
}

/** Focus the checked item (or the first) once a menu has rendered. */
export function focusMenu(el: HTMLElement | null) {
  if (!el) return;
  const target = el.querySelector<HTMLElement>('[aria-checked="true"]') ?? el.querySelector<HTMLElement>(ITEM);
  target?.focus();
}

const openedMenus = new WeakSet<HTMLElement>();
/**
 * Once for each menu that appears. React attaches a ref again without the menu having opened again (StrictMode), and by
 * then the focus may have been moved on: to Edit by the project menu, to the effort levels under the models.
 */
function focusOnOpening(el: HTMLElement | null) {
  if (!el || openedMenus.has(el)) return;
  openedMenus.add(el);
  focusMenu(el);
}

/** The items of a menu, inside a Popover (or `menuSurface` where a menu places itself). Opening focuses the checked or first item. */
export function Menu({ label, className, children }: { label: string; className?: string | undefined; children: ReactNode }) {
  return (
    <div role="menu" aria-label={label} className={[styles.menu, className].filter(Boolean).join(" ")} ref={focusOnOpening} onKeyDown={onMenuKeyDown}>
      {children}
    </div>
  );
}

/** The look of a popover, for a menu that isn't in one. */
export const menuSurface = styles.surface;

/** "Ctrl+Shift+K" → "Control+Shift+K", for aria-keyshortcuts. */
export const ariaKeys = (keys: string) => keys.replace(/\bCtrl\b/g, "Control");

/**
 * One line of a menu: an icon, its text, its key. `checked` makes it a choice, with the check in the icon's place:
 * `radio` when only one of several can be on. `reason` says why it can't be used now, and keeps it reachable.
 */
export function MenuItem({
  icon,
  keys,
  detail,
  danger,
  checked,
  radio,
  reason,
  children,
  onClick,
  ...rest
}: Omit<ButtonHTMLAttributes<HTMLButtonElement>, "role" | "className" | "type"> & {
  icon?: ReactNode;
  /** As in shortcuts.ts: "Ctrl+K". */
  keys?: string | undefined;
  /** What it is set to, at the right in the key's place. */
  detail?: ReactNode;
  danger?: boolean;
  checked?: boolean | undefined;
  radio?: boolean;
  reason?: string | null | undefined;
}) {
  return (
    <button
      type="button"
      role={checked === undefined ? "menuitem" : radio ? "menuitemradio" : "menuitemcheckbox"}
      aria-checked={checked}
      aria-keyshortcuts={keys && ariaKeys(keys)}
      aria-disabled={reason ? true : undefined}
      title={reason ?? undefined}
      data-danger={danger || undefined}
      className={styles.item}
      onClick={(e) => !reason && onClick?.(e)}
      {...rest}
    >
      {(icon || checked !== undefined) && (
        <span className={styles.icon} aria-hidden>
          {icon ?? (checked && <Check size={15} />)}
        </span>
      )}
      <span className={styles.text}>{children}</span>
      {icon && checked && <Check size={15} aria-hidden className={styles.icon} />}
      {detail !== undefined && <span className={styles.end}>{detail}</span>}
      {keys && (
        <span className={styles.end} aria-hidden>
          {keys}
        </span>
      )}
    </button>
  );
}

export const MenuSeparator = () => <div role="separator" className={styles.separator} />;

/** The small name over a group of items. */
export const MenuHeading = ({ id, children }: { id?: string; children: ReactNode }) => (
  <div id={id} className={styles.heading}>
    {children}
  </div>
);
