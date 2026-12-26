import { useContext, useEffect, useRef } from "react";
import { AudioLines, Film, Image, Music, RotateCcw, Trash2, Type } from "lucide-react";
import { keyLabel } from "../../platform";
import { Button } from "../../components/Button";
import { MenuItem, MenuSeparator } from "../../components/Menu";
import { PropertyRow } from "../../components/Section";
import { assetOf, clipName } from "../../domain/clips";
import { clipEnd } from "../../domain/edits";
import { effectName, effectsOf } from "../../domain/effects";
import { holds, sourceAt, speedWords } from "../../domain/speed";
import { lostSays } from "../../domain/moments";
import type { Clip, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { isPictureClip } from "../effects/parts";
import { factsOf } from "./AssetFacts";
import { EffectsSection } from "./EffectsSection";
import { GroupRow } from "./GroupRow";
import { SpeedSection } from "./SpeedSection";
import { clock, Fact, Facts, Fold, Head, Held, Main, More, OpenSection, pairFrom, Poster, seconds, tenths, Times, Why } from "./parts";
import { TransformSection } from "./TransformSection";
import styles from "./parts.module.css";

/** What a clip is, in a word, and its icon where it has no picture. */
export function clipKind(project: Project, clip: Clip): { kind: string; Icon: typeof Film } {
  if (clip.text) return { kind: "Text", Icon: Type };
  if (isPictureClip(project, clip)) return project.media.find((m) => m.id === clip.assetId)?.kind === "image" ? { kind: "Image", Icon: Image } : { kind: "Video", Icon: Film };
  return project.sequence.tracks.find((t) => t.id === clip.trackId)?.role === "music" ? { kind: "Music", Icon: Music } : { kind: "Sound", Icon: AudioLines };
}

export function ClipProperties({ project, clip }: { project: Project; clip: Clip }) {
  const api = useEditorApi();
  const { fps } = project.sequence;
  const asset = assetOf(project.media, clip);
  const name = clipName(project.media, clip, "Clip");
  const group = clip.linkId ? project.sequence.clips.filter((c) => c.linkId === clip.linkId) : [clip];
  const ids = group.map((c) => c.id);
  const partners = group.filter((c) => c.id !== clip.id);
  const tracks = group.map((c) => project.sequence.tracks.find((t) => t.id === c.trackId)!);
  // Linked clips trim together, so a lock on any of their tracks holds them all.
  const lockedTracks = tracks.filter((t) => t?.locked);
  const locked = lockedTracks.length ? `${name} is on a locked track.` : null;
  const { kind, Icon } = clipKind(project, clip);
  // Filters apply to pictures: not to sound or text clips (17B).
  const picture = isPictureClip(project, clip);
  const effects = effectsOf(clip);

  // What the person has just applied in Effects, or the key of one they picked on the timeline, is what they work on next.
  // An effect that comes any other way (an agent's, an undo) opens nothing: they may be in another section.
  const { setOpen } = useContext(OpenSection);
  // Apply puts its preview away before it saves: what was tried last is told apart from what an agent added by being the same.
  const preview = useEditor((s) => (s.effectPreview?.clipId === clip.id ? s.effectPreview.effects : null));
  const tried = useRef(preview);
  const count = useRef(effects.length);
  const effectKey = useEditor((s) => s.selectedKey?.clipId === clip.id && s.selectedKey.target.property === "effect");
  useEffect(() => {
    if (effectKey) setOpen("effects");
  }, [effectKey]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (preview) tried.current = preview;
    else if (effects.length > count.current && JSON.stringify(tried.current) === JSON.stringify(effects)) setOpen("effects");
    count.current = effects.length;
  }, [effects, preview]); // eslint-disable-line react-hooks/exhaustive-deps

  const trim = (edge: "start" | "end", delta: number) => {
    const dir = (edge === "start") === delta < 0 ? "Extended" : "Shortened";
    // Picture and its linked sound are shown as one clip, so they trim together (one undo step).
    const ops = ids.map((id) => ({ type: "trim" as const, clipId: id, edge, delta }));
    void api.getState().edit(ops.length === 1 ? ops[0]! : { type: "batch", ops }, `${dir} ${name} by 1 frame at the ${edge}`, `Trim ${name}`);
  };
  const unlock = () => {
    const ops = lockedTracks.map((t) => ({ type: "track" as const, trackId: t.id, patch: { locked: false } }));
    const refs = lockedTracks.map((t) => t.ref).join(" and ");
    void api.getState().edit(ops.length === 1 ? ops[0]! : { type: "batch", ops }, `Unlocked ${refs}`, `Unlock ${refs}`);
  };
  const refs = tracks.map((t) => t?.ref).filter(Boolean);
  const resetWhy = locked ?? api.getState().unsupported("value");

  return (
    <>
      <Head
        picture={picture ? <Poster project={project} assetId={clip.assetId} icon={<Icon size={18} />} /> : <Icon size={18} />}
        name={name}
        detail={`${kind}, ${tenths(clip.start, fps)} to ${tenths(clipEnd(clip), fps)}`}
        more={`${kind} on ${refs.join(" and its sound on ")}, ${clock(clip.start, fps)} to ${clock(clipEnd(clip), fps)}`}
      >
        <More name={name}>
          {picture && (
            <>
              <MenuItem
                icon={<RotateCcw size={16} />}
                reason={resetWhy}
                onClick={() => void api.getState().edit({ type: "reset", clipIds: [clip.id], section: "transform" }, `Reset Transform on ${name}`, `Reset Transform on ${name}`)}
              >
                Reset transform
              </MenuItem>
              <MenuSeparator />
            </>
          )}
          <MenuItem
            icon={<Trash2 size={16} />}
            danger
            keys="Del"
            reason={locked}
            onClick={() => void api.getState().edit({ type: "delete", clipIds: ids }, ids.length > 1 ? `Deleted ${name} and its sound` : `Deleted ${name}`, `Delete ${name}`)}
          >
            Delete clip
          </MenuItem>
        </More>
      </Head>
      <Main>
        <Why onUnlock={unlock}>{locked}</Why>
        <Why warns>{lostSays(project.sequence.moments, [clip, ...partners].flatMap((c) => (c.tied ?? []).map((t) => t.moment)))}</Why>
        {picture && (
          <Held by={locked}>
            <TransformSection project={project} clip={clip} name={name} locked={locked} />
          </Held>
        )}
        {partners.length > 0 && !api.getState().unsupported("link") && (
          <PropertyRow label={picture ? "Its sound" : "Its picture"}>
            <span className={styles.on}>on {partners.map((c) => project.sequence.tracks.find((t) => t.id === c.trackId)?.ref).join(" and ")}</span>
            <Button title={`Each goes by itself from here on  ${keyLabel("Ctrl+L")}`} disabled={!!locked} onClick={(e) => void pairFrom(e.currentTarget, clip.id)}>
              Separate
            </Button>
          </PropertyRow>
        )}
        <GroupRow seq={project.sequence} group={clip.group} member={{ name, clipIds: ids }} disabled={!!locked} />
      </Main>
      <Held by={locked}>
        {asset && !clip.still && !clip.text && !api.getState().unsupported("speed") && (
          <Fold id="speed" title="Speed" state={speedWords(clip) ?? "100%"}>
            <SpeedSection project={project} clip={clip} name={name} picture={picture} disabled={!!locked} />
          </Fold>
        )}
        {clip.made && (
          <Fold id="made" title="Sound" state={clip.made.asset.name}>
            <Facts>
              {clip.made.params.map((p) => (
                <Fact key={p.name} label={p.name}>
                  {p.value}
                </Fact>
              ))}
            </Facts>
            <Why>Tomada makes this sound, so it needs no file. Ask the chat to change it.</Why>
          </Fold>
        )}
        {(picture || effects.length > 0) && (
          <Fold id="effects" title="Effects" state={effects.map((e) => effectName(e) + (e.bypass ? ", off" : "")).join(", ") || "None"}>
            <EffectsSection clip={clip} name={name} locked={!!locked} picture={picture} />
          </Fold>
        )}
        <Fold id="time" title="Time" state={seconds(clip.duration, fps)}>
          <Times start={clip.start} end={clipEnd(clip)} fps={fps} disabled={!!locked} onTrim={trim}>
            {asset && !clip.made && (
              <Fact label="From">
                <span title={clip.still || holds(clip) ? factsOf(asset, fps) : `Used from ${clock(sourceAt(clip, 0), fps)} to ${clock(sourceAt(clip, clip.duration), fps)}\n${factsOf(asset, fps)}`}>
                  {clip.still ? asset.name : `${asset.name} at ${clock(sourceAt(clip, 0), fps)}`}
                </span>
              </Fact>
            )}
            {asset && asset.status !== "ready" && <Fact label="Status">{asset.statusDetail ?? asset.status}</Fact>}
          </Times>
        </Fold>
      </Held>
    </>
  );
}
