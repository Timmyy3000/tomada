import type { RefObject, Dispatch, SetStateAction } from "react";
import { Eye, EyeOff, Lock, Volume2, VolumeX, Ban, GripVertical } from "lucide-react";
import { IconButton } from "../../components/Button";
import { beginItemDrag } from "../../app/dnd/itemDrag";
import { removeTrackBlocked, staleSolo } from "../../domain/edits";
import type { Id, Track, TrackRole, Sequence } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { TRACK_AREA_LEFT } from "./timelineMath";
import { RoleIcon, TrackMenu } from "./TrackMenu";
import { defaultRole, isAudioTrack, ROLE_LABEL } from "./trackStyle";
import styles from "./Timeline.module.css";
import { KeyLanesToggle } from "../keyframes/KeyLanes";
import { trackName, type TrackReorder } from "./useTrackReorder";

/** A reorder ghost (32 px) at a valid gap ends this far above the rule's centre: its bottom 4 px clear of the line (22H2). */
const GHOST_ABOVE_RULE = 36;

/** A track's head: grip, role icon with its menu, mute or hide, and lock. Drawn inside a Keep: what it shows must be in that Keep's deps. */
export function TrackHead({
  seq,
  track: t,
  top,
  height: h,
  picking,
  moving,
  menuOpen,
  setTrackMenu,
  onCloseMenu,
  trackMenuAnchor,
  roleButtons,
  linkTop,
  linkShown,
  onLinkHover,
}: {
  seq: Sequence;
  track: Track;
  /** Its row's place among the rows, px. */
  top: number;
  height: number;
  picking: boolean;
  moving: TrackReorder;
  menuOpen: boolean;
  setTrackMenu: Dispatch<SetStateAction<Id | null>>;
  onCloseMenu: () => void;
  trackMenuAnchor: RefObject<HTMLButtonElement | null>;
  /** Every track's role button, for the menu's place and for focus after a delete. */
  roleButtons: RefObject<Map<Id, HTMLButtonElement>>;
  /** Where its link to the picture row above goes; null when it has none. */
  linkTop: number | null;
  linkShown: boolean;
  onLinkHover: (on: boolean) => void;
}) {
  const api = useEditorApi();
  const { reorder, kindRows, gripProps, reorderRuleY } = moving;
  const audio = isAudioTrack(t);

  const toggleTrack = (t: Track, key: "hidden" | "muted" | "locked" | "soloed") => {
    // A stale stored solo (see Track.storedSolo): a click clears it in the engine.
    if (key === "soloed" && staleSolo(t)) {
      void api.getState().edit({ type: "track", trackId: t.id, patch: { soloed: false } }, `Cleared the stored solo on ${t.ref}`, `Clear the stored solo on ${t.ref}`);
      return;
    }
    const on = !t[key];
    const verb =
      key === "hidden" ? (on ? "Hid" : "Showed") : key === "muted" ? (on ? "Muted" : "Unmuted") : key === "soloed" ? (on ? "Soloed" : "Stopped soloing") : on ? "Locked" : "Unlocked";
    const doing =
      key === "hidden" ? (on ? "Hide" : "Show") : key === "muted" ? (on ? "Mute" : "Unmute") : key === "soloed" ? (on ? "Solo" : "Stop soloing") : on ? "Lock" : "Unlock";
    void api.getState().edit({ type: "track", trackId: t.id, patch: { [key]: on } }, `${verb} ${t.ref}`, `${doing} ${t.ref}`);
  };

  /*
   * Role and colour are labels for people and the agent. Changing them never
   * changes the mix, compositing or the rendered video; only clip tints and the
   * header icon follow.
   */
  const setRole = (t: Track, role: TrackRole) =>
    void api.getState().edit({ type: "track", trackId: t.id, patch: { role } }, `Set ${t.ref} role to ${ROLE_LABEL[role]}`, `Set ${t.ref} role`);
  const setColor = (t: Track, color: Track["color"]) =>
    void api.getState().edit({ type: "track", trackId: t.id, patch: { color } }, `Set ${t.ref} colour to ${color ?? "automatic"}`, `Set ${t.ref} colour`);
  const resetTrack = (t: Track) => {
    const role = defaultRole(t);
    if (t.role === role && t.color === null) return;
    void api.getState().edit({ type: "track", trackId: t.id, patch: { role, color: null } }, `Reset ${t.ref} to automatic`, `Reset ${t.ref}`);
  };

  const onRoleClick = (t: Track) => {
    if (api.getState().picking) {
      api.getState().completePick({ kind: "track", trackId: t.id, label: t.ref });
      return;
    }
    trackMenuAnchor.current = roleButtons.current.get(t.id) ?? null;
    setTrackMenu((cur) => (cur === t.id ? null : t.id));
  };

  /* Delete track: one edit, one undo. */
  const deleteTrackInfo = (t: Track) => {
    const p = api.getState().project!;
    const count = p.sequence.clips.filter((c) => c.trackId === t.id).length;
    const clips = `${count} clip${count === 1 ? "" : "s"}`;
    return {
      label: count === 0 ? "Delete track" : `Delete track and ${clips}`,
      done: count === 0 ? `Deleted ${t.ref}` : `Deleted ${t.ref} and ${clips}`,
      undo: `Delete ${t.ref}`,
      reason: removeTrackBlocked(p.sequence, t.id) ?? api.getState().unsupportedEdit({ type: "removeTrack", trackId: t.id }),
    };
  };
  const deleteTrack = async (t: Track) => {
    const info = deleteTrackInfo(t);
    if (info.reason) return;
    const order = api.getState().project!.sequence.tracks.map((x) => x.id);
    const at = order.indexOf(t.id);
    setTrackMenu(null);
    await api.getState().edit({ type: "removeTrack", trackId: t.id }, info.done, info.undo);
    // Keep focus in the timeline: the next track's role icon, or the one above.
    const next = order[at + 1] ?? order[at - 1];
    if (next) roleButtons.current.get(next)?.focus();
  };

  return (
    <div className={styles.header} style={{ height: h, width: TRACK_AREA_LEFT }} data-moving={reorder?.id === t.id || undefined}>
      <KeyLanesToggle seq={seq} track={t} />
      {!picking && kindRows(t).length > 1 && (
        <button
          type="button"
          className={styles.grip}
          aria-label={`Move ${trackName(t)}, ${t.ref}`}
          aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
          title="Drag to reorder. Alt+Up or Alt+Down moves one place."
          data-grip={isAudioTrack(t) ? "audio" : "video"}
          data-invalid={(reorder?.id === t.id && !reorder.valid) || undefined}
          {...gripProps(t, top)}
        >
          <GripVertical size={16} aria-hidden />
        </button>
      )}
      {reorder?.id === t.id && (
        <div
          className={styles.reorderGhost}
          // At a valid gap the ghost sits just above the rule, as 22H2 draws it; elsewhere it follows the pointer.
          style={{ top: (reorder.gap === null ? reorder.y - 16 : reorderRuleY(t, reorder.gap) - GHOST_ABOVE_RULE) - top }}
          data-invalid={!reorder.valid || undefined}
          aria-hidden
        >
          <RoleIcon role={t.role} />
          <span>{ROLE_LABEL[t.role]}</span>
          {reorder.valid ? <GripVertical size={16} /> : <Ban size={16} className={styles.reorderBan} />}
        </div>
      )}
      <button
        type="button"
        ref={(el) => {
          if (el) roleButtons.current.set(t.id, el);
          else roleButtons.current.delete(t.id);
        }}
        className={styles.roleBox}
        aria-label={picking ? `Pick track ${t.ref}` : `Track ${t.ref} role and colour`}
        data-name={`${t.ref} · ${ROLE_LABEL[t.role]}`}
        aria-haspopup={picking ? undefined : "menu"}
        aria-expanded={picking ? undefined : menuOpen}
        data-open={menuOpen || undefined}
        title={
          picking
            ? `Pick ${t.ref}`
            : `${t.ref}, ${ROLE_LABEL[t.role]}. Click to change the role or clip color. Drag to the Agent to reference the whole track.`
        }
        onPointerDown={(e) => {
          if (e.button !== 0 || picking) return;
          beginItemDrag({ kind: "reference", target: { kind: "track", trackId: t.id, label: t.ref } }, e);
        }}
        onPointerEnter={() => onLinkHover(true)}
        onPointerLeave={() => onLinkHover(false)}
        onFocus={() => onLinkHover(true)}
        onBlur={() => onLinkHover(false)}
        onClick={() => onRoleClick(t)}
      >
        <RoleIcon role={t.role} />
      </button>
      {linkTop !== null && (
        <span
          className={styles.link}
          data-active={linkShown || undefined}
          style={{ top: linkTop }}
          aria-hidden
        >
          {linkShown && (
            <svg width="12" height="16" viewBox="0 0 12 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round">
              <path d="M3.5 6.5V4a2.5 2.5 0 0 1 5 0v2.5M3.5 9.5V12a2.5 2.5 0 0 0 5 0V9.5M6 5.5v5" />
            </svg>
          )}
        </span>
      )}
      {/* Icon-only (decision 09): visibility or volume at x 91, lock at x 116 on every row. */}
      {audio ? (
        <IconButton
          label={t.muted ? `Unmute ${t.ref}` : `Mute ${t.ref}`}
          aria-pressed={t.muted}
          muted
          className={styles.trackBtn}
          data-slot="state"
          onClick={() => toggleTrack(t, "muted")}
        >
          {t.muted ? <VolumeX size={16} /> : <Volume2 size={16} />}
          {t.soloed && <span className={styles.soloDot} title={`${t.ref} is soloed`} aria-hidden />}
        </IconButton>
      ) : (
        <IconButton
          label={t.hidden ? `Show ${t.ref}` : `Hide ${t.ref}`}
          aria-pressed={t.hidden}
          muted
          className={styles.trackBtn}
          data-slot="state"
          onClick={() => toggleTrack(t, "hidden")}
        >
          {t.hidden ? <EyeOff size={16} /> : <Eye size={16} />}
        </IconButton>
      )}
      <IconButton
        label={t.locked ? `Unlock ${t.ref}` : `Lock ${t.ref}`}
        title={t.locked ? `Unlock ${t.ref}` : `Lock ${t.ref} so edits skip it`}
        aria-pressed={t.locked}
        muted
        className={styles.trackBtn}
        data-slot="lock"
        onClick={() => toggleTrack(t, "locked")}
      >
        <Lock size={15} strokeWidth={t.locked ? 2.75 : 2} />
      </IconButton>
      {menuOpen && !picking && (
        <TrackMenu
          track={t}
          anchorRef={trackMenuAnchor}
          onClose={onCloseMenu}
          onRole={(role) => setRole(t, role)}
          onColor={(c) => setColor(t, c)}
          onReset={() => resetTrack(t)}
          deleteLabel={deleteTrackInfo(t).label}
          deleteReason={deleteTrackInfo(t).reason}
          onDelete={() => void deleteTrack(t)}
          {...(audio ? { onSolo: () => toggleTrack(t, "soloed") } : {})}
        />
      )}
    </div>
  );
}
