import { AudioWaveform, Captions, Clapperboard, Clock, Film, Image, MessageSquare, Mic, MicVocal, Music, PictureInPicture2, Shapes, Type, type LucideIcon } from "lucide-react";
import type { Project, ReferenceTarget, TrackRole } from "../../domain/types";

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
  if (target.kind === "captions") return <Captions size={size} aria-hidden />;
  if (target.kind === "layers") return target.layers.every((l) => l.words) ? <Type size={size} aria-hidden /> : <Shapes size={size} aria-hidden />;
  if (target.kind === "source") {
    const asset = project?.media.find((m) => m.id === target.assetId);
    return asset?.kind === "audio" ? <Music size={size} aria-hidden /> : <Film size={size} aria-hidden />;
  }
  const trackId = target.kind === "track" ? target.trackId : project?.sequence.clips.find((c) => c.id === target.clipId)?.trackId;
  const role = project?.sequence.tracks.find((t) => t.id === trackId)?.role;
  return <RoleIcon role={role} size={size} />;
}
