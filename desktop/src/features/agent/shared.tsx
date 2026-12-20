import type { KeyboardEvent } from "react";
import { AudioWaveform, Clapperboard, Clock, Film, Image, MessageSquare, Mic, MicVocal, Music, PictureInPicture2, Type, type LucideIcon } from "lucide-react";
import type { Project, ReferenceTarget, TrackRole } from "../../domain/types";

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

const ROLE_ICONS: Record<TrackRole, LucideIcon> = {
  video: Film,
  broll: Clapperboard,
  overlay: PictureInPicture2,
  image: Image,
  title: Type,
  audio: Mic,
  dialogue: MessageSquare,
  voiceover: MicVocal,
  music: Music,
  effects: AudioWaveform,
};

export function RoleIcon({ role, size = 14 }: { role: TrackRole | undefined; size?: number }) {
  const Icon = role ? ROLE_ICONS[role] : Film;
  return <Icon size={size} aria-hidden />;
}

export function TargetIcon({ target, project, size = 14 }: { target: ReferenceTarget; project: Project | null; size?: number }) {
  if (target.kind === "range") return <Clock size={size} aria-hidden />;
  if (target.kind === "source") {
    const asset = project?.media.find((m) => m.id === target.assetId);
    return asset?.kind === "audio" ? <Music size={size} aria-hidden /> : <Film size={size} aria-hidden />;
  }
  const trackId = target.kind === "track" ? target.trackId : project?.sequence.clips.find((c) => c.id === target.clipId)?.trackId;
  const role = project?.sequence.tracks.find((t) => t.id === trackId)?.role;
  return <RoleIcon role={role} size={size} />;
}
