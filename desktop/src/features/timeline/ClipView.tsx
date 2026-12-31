import { memo, useLayoutEffect, useRef, useState, type CSSProperties, type MouseEvent as ReactMouseEvent, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { beginItemDrag } from "../../app/dnd/itemDrag";
import { UNKNOWN_LENGTH } from "../../domain/clips";
import type { EditOp } from "../../domain/edits";
import { Link2, Pause, Rewind, Spline } from "lucide-react";
import { create } from "zustand";
import { levelsOf } from "../../domain/mix";
import { backwards, holds, pace, percent, room, sourceSpan, speedRange, speedWords, varies } from "../../domain/speed";
import { formatCompact } from "../../domain/time";
import type { Clip, Frames, MediaAsset, Track } from "../../domain/types";
import { clampTrim } from "./editMath";
import { TiedKeys } from "./Moments";
import type { PlacedScene } from "../../domain/scenes";
import { SceneFace } from "../scenes/SceneFace";
import { timeToX, trimZoneWidth } from "./timelineMath";
import { clipColor, clipTone, colorVar, isAudioTrack } from "./trackStyle";
import styles from "./Timeline.module.css";
import { ClipThumb } from "./ClipThumb";
import { soundLayout, Waveform } from "./Waveform";
import { fmt, GainLine } from "./GainLine";
import { UnplayableMark } from "../media/UnplayableMark";
import { ClipFxBadge } from "../effects/ClipFxBadge";
import { PieceLit } from "./AgentMarks";
import { useLit } from "./agentWork";

/** What a clip does with the pointer. Held in a ref: a clip is drawn again when it changes, not when the timeline is. */
export interface ClipHandlers {
  down: (e: ReactPointerEvent<HTMLElement>, clip: Clip) => void;
  trim: (e: ReactPointerEvent<HTMLElement>, clip: Clip, edge: "start" | "end") => void;
  select: (clip: Clip) => void;
  /** Its menu, under the pointer or, from the keyboard, under the clip. */
  menu: (e: ReactMouseEvent<HTMLElement>, clip: Clip) => void;
  /** A double click: inside the part it is in, or into its scene. */
  open: (clip: Clip) => void;
  /** A scene's place gets the length of the scene. */
  fit: (clip: Clip) => void;
  /** A finished clip volume drag (10D): one edit. */
  gain: (op: EditOp, label: string) => void;
}
export const NO_HANDLERS: ClipHandlers = { down: () => {}, trim: () => {}, select: () => {}, menu: () => {}, open: () => {}, fit: () => {}, gain: () => {} };
export const NO_HANDLERS_REF = { current: NO_HANDLERS };

/** A sound clip's side padding and least width keep its box this wide, however short its time (.clip[data-audio]). */
export const MIN_SOUND_BOX = 16;
/** The pair one of whose clips is pointed at: both show that they belong together. */
const usePointed = create<{ link: string | null }>()(() => ({ link: null }));

/** From this width (px) a clip has room for the marks of what is on it. */
const MARKED = 60;
/** And from this one for how slow and how fast it gets, beside its name. */
const RANGED = 110;
/** From this one for a sign that it stands still, goes back or changes its speed. */
const SIGNED = 14;
/** The least a sound clip's shown name takes, by name: measured once, not each time its clip comes into view. */
const shortestNames = new Map<string, number>();

export const ClipView = memo(function ClipView({
  clip,
  track: t,
  asset,
  start,
  dur,
  ppf,
  from,
  to,
  fps,
  height,
  selected,
  dimmed,
  lifted,
  linked,
  part,
  closed = false,
  away = false,
  silent,
  picking,
  tool,
  referable,
  scene,
  on,
}: {
  clip: Clip;
  track: Track;
  asset: MediaAsset | undefined;
  start: Frames;
  dur: Frames;
  ppf: number;
  /** The part of it in view, px from its left edge. */
  from: number;
  to: number;
  fps: number;
  height: number;
  selected: boolean;
  dimmed: boolean;
  /** In the hand, on its way to another place. */
  lifted?: boolean;
  /** What it is linked to, in words. */
  linked?: string | undefined;
  /** The part of the film it is in, and whether that goes as one now. */
  part?: string | undefined;
  closed?: boolean;
  /** Hidden with it, or out of the part that is open now: it steps back. */
  away?: boolean;
  silent: boolean;
  picking: boolean;
  /** The volume line takes drags only with the Selection tool; with the razor the click splits. */
  tool: "select" | "razor";
  /** Alt-drag references the clip in the Agent. */
  referable: boolean;
  /** The scene of the film it shows, or whose sound it is. */
  scene?: PlacedScene | undefined;
  on: RefObject<ClipHandlers>;
}) {
  const audio = isAudioTrack(t);
  const lit = useLit(clip.id);
  const pointed = usePointed((s) => clip.linkId !== undefined && s.link === clip.linkId);
  // The volume line is drawn only while a sound clip is pointed at or selected: calm, and nothing to work out for the rest.
  const [over, setOver] = useState(false);
  const name = clip.text ? (clip.text.words ? `Title · ${clip.text.words}` : "Title") : scene ? (audio ? String(scene.n) : `Scene ${scene.n}, ${scene.scene.name}`) : (asset?.name ?? "Missing media");
  // A clip is its projected duration less a 2 px trailing gap.
  const width = Math.max(2, timeToX(dur, ppf) - 2);
  const edgeZone = trimZoneWidth(width);
  // Diamonds at the foot of a title; a media clip's keys show only in its track's lanes (17G, 60522).
  const keyTimes = clip.text ? keyframeTimes(clip) : [];
  // Whether the sound clip's name fits is measured as rendered, re-measured when its size changes (a font swap, a rename).
  const nameRef = useRef<HTMLSpanElement>(null);
  // The least a shown name takes: its first three characters and "…" (decision 04), measured where the browser can.
  const [shortest, setShortest] = useState(() => shortestNames.get(name) ?? Math.min(3, name.length) * 6.5 + 8);
  useLayoutEffect(() => {
    const el = nameRef.current;
    if (!el) return;
    const measure = () => {
      const whole = el.scrollWidth;
      const text = el.firstChild;
      let w = whole ? (whole / Math.max(1, name.length)) * Math.min(3, name.length) + 8 : Math.min(3, name.length) * 6.5 + 8;
      if (text && typeof document.createRange === "function") {
        // The first three characters, and a "…" briefly appended so it's measured in the same font (about 10 px, not one character).
        const dots = el.appendChild(document.createTextNode("\u2026"));
        const width = (node: Node, from: number, to: number) => {
          const r = document.createRange();
          r.setStart(node, from);
          r.setEnd(node, to);
          return typeof r.getBoundingClientRect === "function" ? r.getBoundingClientRect().width : 0;
        };
        const prefix = width(text, 0, Math.min(3, name.length));
        const ellipsis = width(dots, 0, 1);
        dots.remove();
        if (prefix > 0 && ellipsis > 0) shortestNames.set(name, (w = prefix + ellipsis));
      }
      setShortest(w);
    };
    const known = shortestNames.get(name);
    if (known === undefined) measure();
    else setShortest(known);
    // Another font changes it: `document.fonts` says when one is in.
    document.fonts?.addEventListener?.("loadingdone", measure);
    return () => document.fonts?.removeEventListener?.("loadingdone", measure);
  }, [name]);
  // The box as drawn: a sound clip's side padding keeps it at least 16 px wide, however short (sfx-pop at Fit: 2.78 px
  // of time in a 16 px box). Its name and waveform go across the box, the waveform's time spread to match.
  const drawW = audio ? Math.max(width, MIN_SOUND_BOX) : width;
  // Short sound (decision 04): the name ellipsises while three characters and "…" fit; below that only the
  // waveform shows, across the clip, and the name stays in the clip's label and title.
  const lay = soundLayout(drawW, height, shortest);
  const nameHidden = audio && lay.nameHidden;
  // The colour chosen for the track, else what the clip is (data-tone). Never changes the video.
  const style = { left: timeToX(start, ppf), width, height, ...(t.color ? { "--clip-tint": colorVar(t.color) } : {}) } as CSSProperties;
  const state = t.hidden ? ", hidden" : silent ? (t.muted ? ", muted" : ", not heard while another track is soloed") : "";
  const speed = speedWords(clip);
  const changes = varies(clip);
  const label = `${picking ? "Pick " : ""}${scene && audio ? `Sound of scene ${scene.n}` : name}, ${t.ref}, ${formatCompact(start, fps)} to ${formatCompact(start + dur, fps)}${t.locked ? ", locked" : ""}${changes ? ", speed changes" : ""}${speed ? `, ${speed.charAt(0).toLowerCase()}${speed.slice(1)}` : ""}${linked ? `, ${linked}` : ""}${part !== undefined ? `, in the group ${part}` : ""}${state}`;
  // How fast it goes, before its name: 80%, two arrows for backwards, a curve for one that changes its speed, and how long a frame stands still.
  // On a short clip its sign alone, in the place of the name.
  const tag = speed && width > SIGNED && (width > MARKED || holds(clip) || backwards(clip) || changes) && (
    <span className={styles.speed} data-speed aria-hidden>
      {holds(clip) ? <Pause size={11} strokeWidth={1} fill="currentColor" /> : backwards(clip) ? <Rewind size={12} strokeWidth={1} fill="currentColor" /> : changes && <Spline size={12} />}
      {changes ? width > RANGED && speedRange(clip, "–") : width > MARKED && (holds(clip) ? `${(dur / fps).toFixed(2)} s` : percent(clip) !== 100 && `${percent(clip)}%`)}
    </span>
  );
  const chain = clip.linkId !== undefined && (pointed || selected) && width > MARKED && <Link2 size={12} className={styles.chain} data-linked aria-hidden />;
  const levels = audio && !closed && (over || selected) ? levelsOf(clip, fps, 0) : null;
  const pps = (drawW / dur) * fps;
  const wave = audio && <Waveform asset={asset} sourceIn={sourceSpan(clip)[0]} pace={pace(clip)} back={backwards(clip)} way={clip.ramps ? clip : undefined} from={from} to={to} width={drawW} ppf={drawW / dur} fps={fps} height={height} top={lay.waveTop} />;
  const body = (
    <div
      className={styles.clip}
      style={style}
      role="button"
      tabIndex={0}
      aria-pressed={selected}
      aria-label={label}
      title={nameHidden || (scene && !audio && width < 130) ? name : undefined}
      data-clip-id={clip.id}
      data-color={clipColor(t)}
      data-tone={t.color ? undefined : clipTone(t, !!clip.text)}
      data-tinted={t.color ? "" : undefined}
      data-selected={selected || undefined}
      data-dim={dimmed || undefined}
      data-lifted={lifted || undefined}
      data-part={part !== undefined || undefined}
      data-away={away || undefined}
      data-locked={t.locked || undefined}
      data-audio={audio || undefined}
      data-film={(!audio && !clip.text) || undefined}
      data-keyframed={keyTimes.length > 0 || undefined}
      data-referable={referable || undefined}
      onPointerEnter={() => {
        if (audio || scene) setOver(true);
        if (clip.linkId !== undefined) usePointed.setState({ link: clip.linkId });
      }}
      onPointerLeave={() => {
        if (audio || scene) setOver(false);
        if (clip.linkId !== undefined) usePointed.setState({ link: null });
      }}
      onPointerDown={(e) => {
        if (referable && e.altKey && e.button === 0) {
          beginItemDrag({ kind: "reference", target: { kind: "clip", clipId: clip.id, label: name, trackRef: t.ref, start, end: start + dur } }, e);
        }
        on.current.down(e, clip);
      }}
      onDoubleClick={() => !picking && on.current.open(clip)}
      onContextMenu={(e) => {
        e.preventDefault();
        if (!picking) on.current.menu(e, clip);
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          // A scene that is selected opens, as on a double click.
          if (scene && selected && !picking) on.current.open(clip);
          else on.current.select(clip);
        }
      }}
    >
      {audio ? (
        <>
          {wave}
          {lit && <PieceLit lit={lit} over width={drawW} ppf={drawW / dur} wave={wave} />}
          {/* Hidden by visibility, not display: it keeps its real width, so the measurement above never flickers. */}
          {!nameHidden && tag}
          <span ref={nameRef} className={styles.name} data-hidden={nameHidden || undefined}>
            {name}
          </span>
          {!nameHidden && chain}
          {!nameHidden && <UnplayableMark asset={asset} className={styles.unplayable} />}
          {levels && (
            <GainLine
              clipId={clip.id}
              levels={levels}
              duration={dur / fps}
              pps={pps}
              width={drawW}
              top={lay.waveTop}
              bottom={height - 3}
              editable={!t.locked && !picking && tool === "select"}
              onCommit={(op, label) => on.current.gain(op, label)}
              // As a body click: a clip already in the selection keeps the selection as it is.
              onSelect={() => !selected && on.current.select(clip)}
            />
          )}
        </>
      ) : scene ? (
        <>
          <SceneFace of={scene} dur={dur} ppf={ppf} width={width} height={height} fps={fps} lively={(over || selected) && !picking} onOpen={() => on.current.open(clip)} onFit={() => on.current.fit(clip)} />
          {lit && <PieceLit lit={lit} over width={width} ppf={ppf} />}
        </>
      ) : (
        <>
          {!clip.text && <ClipThumb asset={asset} />}
          {lit && <PieceLit lit={lit} over={!clip.text} width={width} ppf={ppf} />}
          {tag}
          {width >= 18 && !(tag && width <= MARKED) && <span className={styles.name}>{clip.text?.words || name}</span>}
          {chain}
          <UnplayableMark asset={asset} className={styles.unplayable} />
          {width > MARKED && <ClipFxBadge clip={clip} />}
          {keyTimes.map((at) => (
            <span key={at} className={styles.keyframe} style={{ left: timeToX(at, ppf) }} aria-hidden />
          ))}
        </>
      )}
      <TiedKeys of={clip.tied?.filter((t) => t.at >= 0 && t.at <= clip.duration)} start={0} ppf={ppf} />
      {/* Trim zones on every unlocked clip: no visible handle, the resize cursor on hover (item 29). */}
      {!t.locked && !picking && !closed && edgeZone > 0 && (
        <>
          <span className={styles.handle} style={{ width: edgeZone }} data-edge="start" onPointerDown={(e) => on.current.trim(e, clip, "start")} aria-hidden />
          <span className={styles.handle} style={{ width: edgeZone }} data-edge="end" onPointerDown={(e) => on.current.trim(e, clip, "end")} aria-hidden />
        </>
      )}
    </div>
  );
  if (!selected || !levels?.gains.length) return body;
  return (
    <>
      {body}
      {levels.gains.map((g, i) => {
        // Where the ramp has come to its level; a change too short for it goes without.
        const at = (g.offset + g.ramp) * pps;
        return (g.duration - 2 * g.ramp) * pps < 72 ? null : (
          <span key={g.id ?? i} className={styles.gainTag} style={{ left: timeToX(start, ppf) + at + 14 }} aria-hidden>
            {fmt(g.gainDb)}
          </span>
        );
      })}
    </>
  );
});

/** Times (frames from the clip start) that hold a keyframe on any property. */
function keyframeTimes(clip: Clip): Frames[] {
  const at = new Set<Frames>();
  for (const { keys } of clip.keyframes ?? []) for (const k of keys) if (k.at >= 0 && k.at <= clip.duration) at.add(k.at);
  return [...at].sort((a, b) => a - b);
}

/** The source left outside the clip on the edge being trimmed, while that makes the clip longer. */
export function TrimGhost({ clip, asset, edge, delta, ppf }: { clip: Clip; asset: MediaAsset; edge: "start" | "end"; delta: Frames; ppf: number }) {
  if (clip.still || holds(clip) || asset.duration === UNKNOWN_LENGTH) return null;
  const d = clampTrim(clip, edge, delta, asset.duration);
  if (edge === "start" ? d >= 0 : d <= 0) return null;
  // The part of the source left outside the clip on the edge being trimmed.
  const free = room(clip, asset.duration);
  const until = clip.start + clip.duration;
  const from = edge === "start" ? Math.max(0, clip.start - free.start) : until + d;
  const to = edge === "start" ? clip.start + d : until + free.end;
  if (to - from <= 0) return null;
  return <span className={styles.ghost} style={{ left: timeToX(from, ppf), width: timeToX(to - from, ppf) }} aria-hidden />;
}
