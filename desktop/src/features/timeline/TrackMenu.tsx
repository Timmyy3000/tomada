import { useCallback, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { AudioLines, ChevronRight, Clapperboard, Film, Image, MessageSquare, MicVocal, Music, PictureInPicture2, Type, Zap } from "lucide-react";
import { MenuHeading, MenuItem, MenuSeparator } from "../../components/Menu";
import { staleSolo } from "../../domain/edits";
import type { Track, TrackRole } from "../../domain/types";
import { PlacedMenu, underHead, type MenuPlace } from "./PlacedMenu";
import { clipColor, colorName, colorVar, isAudioTrack, ROLE_LABEL, rolesFor, TRACK_COLORS } from "./trackStyle";
import styles from "./TrackMenu.module.css";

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

/**
 * What a track's head has no room for: solo and lock (and hide or mute, while the head shows the lock), its role, the
 * colour of its clips, its place, its keyframes and deleting it. Roles open beside it. It stays open after a role, and
 * closes after a colour or an action.
 */
export function TrackMenu({
  track: t,
  anchor,
  onClose,
  onRole,
  onColor,
  onReset,
  onToggle,
  onMove,
  keyframes,
  deleteLabel,
  deleteReason,
  onDelete,
}: {
  track: Track;
  /** The kind icon: the menu opens under its head, and focus goes back to it. */
  anchor: HTMLButtonElement;
  onClose: () => void;
  onRole: (role: TrackRole) => void;
  onColor: (color: Track["color"]) => void;
  onReset: () => void;
  onToggle: (key: "hidden" | "muted" | "locked" | "soloed") => void;
  /** Up (-1) and down (1) among the tracks of its kind; null at that end. */
  onMove: Record<"up" | "down", (() => void) | null>;
  /** The track's keyframe lanes; null for sound. `none`: nothing on it is animated. */
  keyframes: { open: boolean; none: boolean; toggle: () => void } | null;
  /** "Delete track" or "Delete track and 3 clips". */
  deleteLabel: string;
  /** Why the track can't be deleted (locked, last of its kind, or the client can't); null when it can. */
  deleteReason: string | null;
  onDelete: () => void;
}) {
  const [roles, setRoles] = useState<(MenuPlace & { from: HTMLElement }) | null>(null);
  const roleRow = useRef<HTMLDivElement>(null);
  const [at] = useState(() => underHead(anchor));
  const audio = isAudioTrack(t);
  const run = (f: () => void) => () => {
    onClose();
    anchor.focus();
    f();
  };
  const openRoles = () => {
    const from = roleRow.current!.querySelector("button")!;
    const r = from.getBoundingClientRect();
    // Beside this menu, its first line level with this one.
    setRoles({ x: r.right + 11, y: r.top - 7, from });
  };
  const closeRoles = useCallback(() => {
    setRoles(null);
    roleRow.current?.querySelector("button")?.focus();
  }, []);
  const onKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    e.stopPropagation();
    const on = document.activeElement as HTMLElement;
    if (roleRow.current?.contains(on)) return e.key === "ArrowRight" ? openRoles() : undefined;
    // Left and right go through the colours.
    const colors = [...e.currentTarget.querySelectorAll<HTMLElement>(`.${styles.swatch}`)];
    const i = colors.indexOf(on);
    if (i >= 0) colors[(i + (e.key === "ArrowRight" ? 1 : -1) + colors.length) % colors.length]!.focus();
  };
  const color = clipColor(t);
  return (
    <>
      <PlacedMenu label={`Track ${t.ref} role and colour`} at={at} anchor={anchor} width={236} first onClose={onClose} onKeyDown={onKeyDown}>
        <MenuHeading>{t.ref}</MenuHeading>
        {audio && (
          <MenuItem title={staleSolo(t) ? "Stored solo, not applied. Choose to clear it." : "Hear only this track"} onClick={run(() => onToggle("soloed"))}>
            {t.soloed ? "Stop solo" : "Solo"}
          </MenuItem>
        )}
        <MenuItem title={t.locked ? undefined : "Edits skip a locked track"} onClick={run(() => onToggle("locked"))}>
          {t.locked ? "Unlock" : "Lock"}
        </MenuItem>
        {/* The head shows the lock then, in the place of this. */}
        {t.locked && <MenuItem onClick={run(() => onToggle(audio ? "muted" : "hidden"))}>{audio ? (t.muted ? "Unmute" : "Mute") : t.hidden ? "Show" : "Hide"}</MenuItem>}
        <MenuSeparator />
        <div ref={roleRow} className={styles.roles}>
          <MenuItem
            aria-haspopup="menu"
            aria-expanded={!!roles}
            detail={
              <span className={styles.more}>
                {ROLE_LABEL[t.role]}
                <ChevronRight size={14} aria-hidden />
              </span>
            }
            onClick={openRoles}
          >
            Role
          </MenuItem>
        </div>
        <div role="group" aria-labelledby={`color-h-${t.id}`}>
          <MenuHeading id={`color-h-${t.id}`}>Clip colour</MenuHeading>
          <div className={styles.swatches}>
            {TRACK_COLORS.map((c) => (
              <button
                key={c}
                type="button"
                role="menuitemradio"
                // The automatic colour shows as selected too, so there's always a current swatch.
                aria-checked={color === c}
                aria-label={colorName(c)}
                title={colorName(c)}
                className={styles.swatch}
                style={{ background: colorVar(c) }}
                onClick={run(() => t.color !== c && onColor(c))}
              />
            ))}
          </div>
        </div>
        <MenuItem title="Its own role and colour again. It never changes the video." onClick={run(onReset)}>
          Reset to automatic
        </MenuItem>
        <MenuSeparator />
        <MenuItem keys="Alt+Up" disabled={!onMove.up} onClick={run(() => onMove.up?.())}>
          Move up
        </MenuItem>
        <MenuItem keys="Alt+Down" disabled={!onMove.down} onClick={run(() => onMove.down?.())}>
          Move down
        </MenuItem>
        {keyframes && (
          <MenuItem reason={keyframes.none ? "Nothing on this track is animated." : null} onClick={run(keyframes.toggle)}>
            {keyframes.open ? "Hide keyframes" : "Show keyframes"}
          </MenuItem>
        )}
        <MenuSeparator />
        <MenuItem danger reason={deleteReason} onClick={onDelete}>
          {deleteLabel}
        </MenuItem>
      </PlacedMenu>
      {roles && (
        <PlacedMenu
          label="Role"
          at={roles}
          anchor={roles.from}
          width={180}
          onClose={closeRoles}
          onKeyDown={(e) => {
            if (e.key !== "ArrowLeft") return;
            e.preventDefault();
            e.stopPropagation();
            closeRoles();
          }}
        >
          {rolesFor(t).map((role) => (
            <MenuItem
              key={role}
              icon={<RoleIcon role={role} />}
              checked={t.role === role}
              radio
              onClick={() => {
                if (t.role !== role) onRole(role);
                closeRoles();
              }}
            >
              {ROLE_LABEL[role]}
            </MenuItem>
          ))}
        </PlacedMenu>
      )}
    </>
  );
}
