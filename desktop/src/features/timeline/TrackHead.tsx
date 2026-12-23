import type { RefObject, Dispatch, SetStateAction } from "react";
import { Eye, EyeOff, Link2, Lock, Volume2, VolumeX } from "lucide-react";
import { beginItemDrag } from "../../app/dnd/itemDrag";
import { removeTrackBlocked, staleSolo } from "../../domain/edits";
import type { Id, Track, TrackRole, Sequence } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { RoleIcon, TrackMenu } from "./TrackMenu";
import { defaultRole, isAudioTrack, ROLE_LABEL } from "./trackStyle";
import styles from "./Timeline.module.css";
import { TrackStrip } from "../mixer/TrackStrip";
import { KeyLanesToggle, lanesOf } from "../keyframes/KeyLanes";
import type { TrackReorder } from "./useTrackReorder";

/**
 * A track's head: the arrow of its keyframes, its kind, and its eye or speaker, or its lock while it is locked; with the
 * mixer open, its level. All else is in the menu of its kind. Drawn inside a Keep: what it shows must be in that Keep's deps.
 */
export function TrackHead({
  seq,
  track: t,
  top,
  height: h,
  width,
  mixer,
  on,
  picking,
  moving,
  menuOpen,
  setTrackMenu,
  onCloseMenu,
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
  width: number;
  /** Its level is here, in place of its speaker. */
  mixer: boolean;
  /** Something selected is on it. */
  on: boolean;
  picking: boolean;
  moving: TrackReorder;
  menuOpen: boolean;
  setTrackMenu: Dispatch<SetStateAction<Id | null>>;
  onCloseMenu: () => void;
  /** Every track's role button, for the menu's place and for focus after a delete. */
  roleButtons: RefObject<Map<Id, HTMLButtonElement>>;
  /** Where its link to the picture row above goes; null when it has none. */
  linkTop: number | null;
  linkShown: boolean;
  onLinkHover: (on: boolean) => void;
}) {
  const api = useEditorApi();
  const { reorder } = moving;
  const lanesOpen = useEditor((s) => s.keyLanes.includes(t.id));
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
   * head's icon follow.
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

  const Kind = <RoleIcon role={t.role} size={15} />;
  const lanes = audio ? null : { open: lanesOpen, none: !lanesOf(seq, t).length, toggle: () => api.getState().toggleKeyLanes(t.id) };
  const State = t.locked ? Lock : audio ? (t.muted ? VolumeX : Volume2) : t.hidden ? EyeOff : Eye;
  const verb = t.locked ? "Unlock" : audio ? (t.muted ? "Unmute" : "Mute") : t.hidden ? "Show" : "Hide";
  return (
    <div className={styles.header} style={{ height: h, width }} data-head data-mixer={mixer || undefined} data-on={on || undefined}>
      {!mixer && <KeyLanesToggle seq={seq} track={t} />}
      <button
        type="button"
        ref={(el) => {
          if (el) roleButtons.current.set(t.id, el);
          else roleButtons.current.delete(t.id);
        }}
        className={styles.kind}
        aria-label={picking ? `Pick track ${t.ref}` : `Track ${t.ref} role and colour`}
        data-name={`${t.ref} · ${ROLE_LABEL[t.role]}`}
        data-grip={audio ? "audio" : "video"}
        data-invalid={(reorder?.id === t.id && !reorder.valid) || undefined}
        aria-haspopup={picking ? undefined : "menu"}
        aria-expanded={picking ? undefined : menuOpen}
        aria-keyshortcuts={picking ? undefined : "Alt+ArrowUp Alt+ArrowDown"}
        title={picking ? `Pick ${t.ref}` : `${t.ref}, ${ROLE_LABEL[t.role]}. Click for its menu. Drag it up or down to move the track, or to the Agent to point at it.`}
        onPointerDown={picking ? undefined : moving.onIconPointerDown(t, top, (e) => beginItemDrag({ kind: "reference", target: { kind: "track", trackId: t.id, label: t.ref } }, e))}
        onKeyDown={picking ? undefined : moving.onIconKeyDown(t)}
        onPointerEnter={() => onLinkHover(true)}
        onPointerLeave={() => onLinkHover(false)}
        onFocus={() => onLinkHover(true)}
        onBlur={() => onLinkHover(false)}
        onClick={() => !moving.dragged.current && onRoleClick(t)}
        onContextMenu={(e) => {
          e.preventDefault();
          if (!picking) onRoleClick(t);
        }}
      >
        {Kind}
      </button>
      {/* What it is linked to shows while either icon is pointed at or focused. */}
      {linkTop !== null && linkShown && (
        <span className={styles.link} style={{ top: linkTop }} aria-hidden>
          <Link2 size={13} />
        </span>
      )}
      {mixer ? <TrackStrip seq={seq} track={t} /> : <button
        type="button"
        className={styles.state}
        data-slot="state"
        aria-label={`${verb} ${t.ref}`}
        title={`${verb} ${t.ref}`}
        aria-pressed={t.locked || (audio ? t.muted : t.hidden)}
        onClick={() => toggleTrack(t, t.locked ? "locked" : audio ? "muted" : "hidden")}
      >
        <State size={15} aria-hidden />
        {t.soloed && <span className={styles.soloDot} title={`${t.ref} is soloed`} aria-hidden />}
      </button>}
      {menuOpen && !picking && (
        <TrackMenu
          track={t}
          anchor={roleButtons.current.get(t.id)!}
          onClose={onCloseMenu}
          onRole={(role) => setRole(t, role)}
          onColor={(c) => setColor(t, c)}
          onReset={() => resetTrack(t)}
          onToggle={(key) => toggleTrack(t, key)}
          onMove={{ up: moving.step(t, -1), down: moving.step(t, 1) }}
          keyframes={lanes}
          deleteLabel={deleteTrackInfo(t).label}
          deleteReason={deleteTrackInfo(t).reason}
          onDelete={() => void deleteTrack(t)}
        />
      )}
    </div>
  );
}
