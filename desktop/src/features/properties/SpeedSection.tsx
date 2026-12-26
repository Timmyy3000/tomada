import { useState, type KeyboardEvent } from "react";
import { Button } from "../../components/Button";
import { NumberField } from "../../components/NumberField";
import { PropertyRow } from "../../components/Section";
import { Select } from "../../components/Select";
import { Slider } from "../../components/Slider";
import { Switch } from "../../components/Switch";
import { clipEnd } from "../../domain/edits";
import { anyLater, backwards, behindHold, groupOf, holds, laterThan, lasting, lengths, nextPercent, percent, played, speedRange, SPEEDS, varies } from "../../domain/speed";
import type { Clip, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { holdAt, holdTime, setHoldTime, setLength, setSpeed, turn, usePush } from "../timeline/speedEdits";
import { clock, seconds, Why } from "./parts";
import css from "./parts.module.css";

/** The slider: 25% to 400%, with 100% in the middle. A little to either side of it is 100% as well. */
const [LEAST, MOST] = [-200, 200];
const [SLOWEST, FASTEST] = [25, 400];
const toSlider = (percent: number) => Math.min(MOST, Math.max(LEAST, Math.round(Math.log2(percent / 100) * 100)));
const fromSlider = (at: number) => (Math.abs(at) < 5 ? 100 : Math.round(2 ** (at / 100) * 100));

/** How fast a clip goes, which way, and a frame of it that stands still (docs/speed.md). */
export function SpeedSection({ project, clip, name, picture, disabled }: { project: Project; clip: Clip; name: string; picture: boolean; disabled: boolean }) {
  const api = useEditorApi();
  const seq = project.sequence;
  const { fps } = seq;
  const frame = useEditor((s) => s.frame);
  const push = usePush((s) => s.push);
  const [hand, setHand] = useState<number | null>(null);
  const [wait, setWait] = useState(holdTime);
  const say = (why: string | null) => void (why && api.getState().notify(why));

  const later = anyLater(holds(clip) ? behindHold(seq, clip) : laterThan(seq, groupOf(seq, clip))) && (
    <PropertyRow label="Later clips">
      <Select
        label="Later clips"
        value={push ? "move" : "stay"}
        options={[
          { value: "move", label: "Move along" },
          { value: "stay", label: "Stay where they are" },
        ]}
        onChange={(v) => usePush.setState({ push: v === "move" })}
      />
    </PropertyRow>
  );
  const { least, most } = holds(clip) ? { least: 1, most: Infinity } : lengths(clip);
  const inSeconds = (f: number) => (f === Infinity ? f : Number((f / fps).toFixed(2)));
  const length = (label: string, now: number) => (
    <NumberField
      label={label}
      value={inSeconds(now)}
      unit="s"
      least={inSeconds(least)}
      most={inSeconds(most)}
      decimals={2}
      disabled={disabled}
      onCommit={(v) => setLength(api, clip, name, Math.min(most, Math.max(least, Math.round(v * fps))), push)}
    />
  );

  if (holds(clip))
    return (
      <>
        <PropertyRow label="Hold for">{length("Hold for", clip.duration)}</PropertyRow>
        {later}
        <Why>One frame, standing still.</Why>
      </>
    );

  const inside = frame > clip.start && frame < clipEnd(clip);
  const hold = picture && (
    <PropertyRow wide label={`Hold the frame at ${clock(Math.min(Math.max(frame, clip.start), clipEnd(clip)), fps)}`}>
      <NumberField
        label="Seconds to hold it"
        value={wait}
        unit="s"
        least={0.05}
        most={600}
        decimals={2}
        disabled={disabled}
        onCommit={async (v) => {
          setHoldTime(v);
          setWait(v);
          return null;
        }}
      />
      <Button disabled={disabled || !inside} title={inside ? "This frame stands still, and all behind it waits" : "Move the playhead onto this clip"} onClick={() => void holdAt(api, clip, name).then(say)}>
        Hold
      </Button>
    </PropertyRow>
  );

  if (varies(clip))
    return (
      <>
        <PropertyRow label="Speed">
          <span>Changes, {speedRange(clip)}</span>
        </PropertyRow>
        {hold}
        <Why>To change it, ask the chat. One speed or length for all of the clip would undo it.</Why>
      </>
    );

  const shown = hand ?? percent(clip);
  const lasts = hand === null ? clip.duration : lasting(clip, shown);
  const change = (to: number) => setSpeed(api, clip, name, to, push);
  // By key it goes a whole percent at a time, on to the next that makes a difference, and is saved when the key is let go.
  const onKey = (e: KeyboardEvent) => {
    const by = { ArrowUp: 1, ArrowRight: 1, ArrowDown: -1, ArrowLeft: -1 }[e.key] as 1 | -1 | undefined;
    if (!by) return;
    e.preventDefault();
    setHand(nextPercent(clip, shown, by, SLOWEST, FASTEST));
  };
  const letGo = () => {
    if (hand === null) return;
    setHand(null);
    if (hand !== percent(clip)) void change(hand).then(say);
  };
  return (
    <>
      <PropertyRow label="Speed">
        <Slider label="Speed" min={LEAST} max={MOST} value={toSlider(shown)} valueText={`${shown}%`} disabled={disabled} onDrag={(v) => setHand(v === null ? null : fromSlider(v))} onCommit={(v) => void change(fromSlider(v)).then(say)} onKeyDown={onKey} onKeyUpCapture={letGo} />
        <NumberField label="Speed in percent" value={shown} unit="%" least={SPEEDS.least} most={SPEEDS.most} disabled={disabled} onCommit={(v) => change(v)} />
      </PropertyRow>
      <PropertyRow wide label="Play backwards">
        <Switch label="Play backwards" checked={backwards(clip)} disabled={disabled} onChange={() => void turn(api, clip, name, push).then(say)} />
      </PropertyRow>
      <PropertyRow label="New length">
        {shown !== 100 && <span className={css.dim}>was {seconds(Math.round(played(clip)), fps)}</span>}
        {length("New length", lasts)}
      </PropertyRow>
      {later}
      {hold}
    </>
  );
}
