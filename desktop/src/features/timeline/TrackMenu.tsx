import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type RefObject } from "react";
import { createPortal } from "react-dom";
import { AudioLines, Check, Clapperboard, Film, Headphones, Image, MessageSquare, MicVocal, Music, PictureInPicture2, Trash2, Type, Zap } from "lucide-react";
import { staleSolo } from "../../domain/edits";
import type { Track, TrackRole } from "../../domain/types";
import { colorName, colorVar, clipColor, ROLE_LABEL, rolesFor, TRACK_COLORS } from "./trackStyle";
import styles from "./Timeline.module.css";

export function RoleIcon({ role, size = 16 }: { role: TrackRole; size?: number }) {
  switch (role) {
    case "broll":
      return <Clapperboard size={size} aria-hidden />;
    case "overlay":
      return <PictureInPicture2 size={size} aria-hidden />;
    case "image":
      return <Image size={size} aria-hidden />;
    case "title":
      return <Type size={size} aria-hidden />;
    case "audio":
      return <AudioLines size={size} aria-hidden />;
    case "dialogue":
      return <MessageSquare size={size} aria-hidden />;
    case "voiceover":
      return <MicVocal size={size} aria-hidden />;
    case "music":
      return <Music size={size} aria-hidden />;
    case "effects":
      return <Zap size={size} aria-hidden />;
    default:
      return <Film size={size} aria-hidden />;
  }
}

const MENU_WIDTH = 228;

/**
 * Role and clip colour for one track. Rendered with fixed positioning under
 * the role icon so the timeline's scroll area can't clip it. Arrow keys move
 * through every row and swatch, Enter applies, Esc closes and returns focus to
 * the icon. The menu stays open after a change so role and colour can both be
 * set; an outside click or Esc closes it.
 */
export function TrackMenu({
  track: t,
  anchorRef,
  onClose,
  onRole,
  onColor,
  onReset,
  deleteLabel,
  deleteReason,
  onDelete,
  onSolo,
}: {
  track: Track;
  anchorRef: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onRole: (role: TrackRole) => void;
  onColor: (color: Track["color"]) => void;
  onReset: () => void;
  /** "Delete track" or "Delete track and 3 clips". */
  deleteLabel: string;
  /** Why the track can't be deleted (locked, last of its kind, or the client can't); null when it can. */
  deleteReason: string | null;
  onDelete: () => void;
  /** Sound tracks: Solo lives here, since the header's last slot is Lock (decision 09). */
  onSolo?: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ left: number; top?: number; bottom?: number }>({ left: 0, top: 0 });

  useLayoutEffect(() => {
    const r = anchorRef.current?.getBoundingClientRect();
    if (!r) return;
    const h = ref.current?.offsetHeight ?? 0;
    const vw = window.innerWidth || 1024;
    const vh = window.innerHeight || 768;
    const left = Math.max(8, Math.min(r.left, vw - MENU_WIDTH - 8));
    // Below the icon when it fits, otherwise above it.
    setPos(h > 0 && r.bottom + 4 + h > vh - 8 ? { left, bottom: vh - r.top + 4 } : { left, top: r.bottom + 4 });
  }, [anchorRef]);

  // Focus the current role when the menu opens.
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>('[role="menuitemradio"][aria-checked="true"]')?.focus();
  }, []);

  useEffect(() => {
    const close = (refocus: boolean) => {
      onClose();
      if (refocus) anchorRef.current?.focus();
    };
    const onDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (ref.current?.contains(target) || anchorRef.current?.contains(target)) return;
      close(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      close(true);
    };
    document.addEventListener("pointerdown", onDown);
    window.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("pointerdown", onDown);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [onClose, anchorRef]);

  const onKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    const keys = ["ArrowDown", "ArrowUp", "ArrowLeft", "ArrowRight", "Home", "End"];
    if (!keys.includes(e.key)) {
      if (e.key === "Tab") e.preventDefault();
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    const items = Array.from(ref.current?.querySelectorAll<HTMLElement>("[data-menu-item]") ?? []);
    const i = items.indexOf(document.activeElement as HTMLElement);
    const n = items.length;
    const next =
      e.key === "Home" ? 0 : e.key === "End" ? n - 1 : e.key === "ArrowDown" || e.key === "ArrowRight" ? (i + 1) % n : (i - 1 + n) % n;
    items[next]?.focus();
  };

  const color = clipColor(t);
  // Portal to body: the timeline's sticky headers and scroll area form stacking
  // contexts that would otherwise cover the menu's lower rows.
  return createPortal(
    <div
      ref={ref}
      role="menu"
      aria-label={`Track ${t.ref} role and colour`}
      className={styles.trackMenu}
      style={{ left: pos.left, ...(pos.top !== undefined ? { top: pos.top } : { bottom: pos.bottom }) }}
      onKeyDown={onKeyDown}
      onPointerDown={(e) => e.stopPropagation()}
    >
      <div role="group" aria-labelledby={`role-h-${t.id}`}>
        <div id={`role-h-${t.id}`} className={styles.menuHeading}>
          Track {t.ref} · role
        </div>
        {rolesFor(t).map((role) => (
          <button
            key={role}
            type="button"
            role="menuitemradio"
            aria-checked={t.role === role}
            data-menu-item
            tabIndex={-1}
            className={styles.roleRow}
            onClick={() => t.role !== role && onRole(role)}
          >
            <RoleIcon role={role} />
            <span className={styles.flex}>{ROLE_LABEL[role]}</span>
            {t.role === role && <Check size={14} aria-hidden />}
          </button>
        ))}
      </div>
      <div role="group" aria-labelledby={`color-h-${t.id}`}>
        <div id={`color-h-${t.id}`} className={styles.menuHeading}>
          Clip color
        </div>
        <div className={styles.swatches}>
          {TRACK_COLORS.map((c) => {
            // The automatic colour shows as selected too, so there's always a current swatch.
            const on = color === c;
            return (
              <button
                key={c}
                type="button"
                role="menuitemradio"
                aria-checked={on}
                aria-label={colorName(c)}
                title={colorName(c)}
                data-menu-item
                tabIndex={-1}
                className={styles.swatch}
                style={{ background: colorVar(c) }}
                onClick={() => {
                  if (t.color !== c) onColor(c);
                  // A colour is the menu's last choice (L18): picking one closes it, back on the role icon.
                  onClose();
                  anchorRef.current?.focus();
                }}
              >
                {on && <Check size={14} aria-hidden />}
              </button>
            );
          })}
        </div>
      </div>
      <button
        type="button"
        role="menuitem"
        data-menu-item
        tabIndex={-1}
        className={styles.resetBtn}
        title="Colour applies to current and future clips on this track. It never changes the video."
        onClick={onReset}
      >
        Reset to automatic
      </button>
      {onSolo && (
        <>
          <div role="separator" className={styles.menuSeparator} />
          <button
            type="button"
            role="menuitemcheckbox"
            aria-checked={t.soloed}
            data-menu-item
            tabIndex={-1}
            className={styles.roleRow}
            title={staleSolo(t) ? "Stored solo, not applied. Choose to clear it." : "Hear only this track"}
            onClick={onSolo}
          >
            <Headphones size={16} aria-hidden />
            <span className={styles.flex}>Solo</span>
            {t.soloed && <Check size={14} aria-hidden />}
          </button>
        </>
      )}
      <div role="separator" className={styles.menuSeparator} />
      <button
        type="button"
        role="menuitem"
        data-menu-item
        tabIndex={-1}
        className={styles.deleteRow}
        aria-disabled={deleteReason ? true : undefined}
        aria-describedby={deleteReason ? `delete-why-${t.id}` : undefined}
        title={deleteReason ?? undefined}
        onClick={() => !deleteReason && onDelete()}
      >
        <Trash2 size={16} aria-hidden />
        <span className={styles.flex}>{deleteLabel}</span>
      </button>
      {deleteReason && (
        <p id={`delete-why-${t.id}`} className={styles.srOnly}>
          {deleteReason}
        </p>
      )}
    </div>,
    document.body,
  );
}
