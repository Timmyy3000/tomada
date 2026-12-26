import { useState } from "react";
import { Captions, Eye, EyeOff, Lock, LockOpen } from "lucide-react";
import { Button } from "../../components/Button";
import { MenuItem } from "../../components/Menu";
import { NumberField } from "../../components/NumberField";
import { PropertyRow } from "../../components/Section";
import { Select, type Option } from "../../components/Select";
import { Tabs } from "../../components/Tabs";
import { cuesOf, DEFAULT_CAPTION_STYLE, litOf, styleOf } from "../../domain/captions";
import { formatCompact } from "../../domain/time";
import type { CaptionLook, CaptionStyle, Cue, Sequence } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { GroupRow } from "../properties/GroupRow";
import { ColorField } from "../properties/TextFields";
import { clock, Fact, Facts, Fold, Head, HeadSwitch, Held, Main, More, tenths, Value, Why } from "../properties/parts";
import styles from "../properties/parts.module.css";

const FONTS: Option<string>[] = ["DM Sans", "Manrope"].map((f) => ({ value: f, label: f }));
const WEIGHTS: Option<string>[] = [
  { value: "400", label: "Regular" },
  { value: "500", label: "Medium" },
  { value: "600", label: "Semibold" },
  { value: "700", label: "Bold" },
];
/** The engine's own (docs/captions.md). */
const SIZE = { least: 8, most: 400 };
const OUTLINE = { least: 0, most: 200 };
/** What an outline begins with when its colour is chosen first. */
const FIRST_OUTLINE = 4;
type Place = Extract<CaptionStyle["position"], string>;
/** A place of its own, which the chat gives. */
const CUSTOM = "custom";
const POSITIONS: Option<Place>[] = [
  { value: "bottom", label: "Bottom" },
  { value: "middle", label: "Middle" },
  { value: "top", label: "Top" },
];
const BACKGROUNDS: Option<CaptionStyle["background"]>[] = [
  { value: "none", label: "Nothing" },
  { value: "box", label: "A box" },
];
const LOOKS: Option<CaptionLook>[] = [
  { value: "none", label: "Off" },
  { value: "color", label: "Colour" },
  { value: "box", label: "Box" },
  { value: "pop", label: "Pop" },
];
const same = (a: CaptionStyle, b: CaptionStyle) => (Object.keys(a) as (keyof CaptionStyle)[]).every((k) => a[k] === b[k]);

/** 18F: a caption, and the style of all captions or of this one, each with its own Reset. Sizes are project pixels. */
export function CaptionStyleSection({ seq, cue }: { seq: Sequence; cue: Cue }) {
  const api = useEditorApi();
  const [scope, setScope] = useState<"all" | "this">("all");
  const track = seq.captions!;
  const style = scope === "all" ? track.style : styleOf(track, cue);
  const look = style.look ?? "none";
  const free = typeof style.position === "object" ? style.position : null;
  const where = scope === "all" ? "all captions" : `the caption at ${formatCompact(cue.start, seq.fps)}`;
  const target = scope === "this" ? { cueId: cue.id } : {};
  const locked = track.locked ? "The captions track is locked." : null;
  const blocked = locked ?? api.getState().unsupported("captionStyle");
  const canReset = !blocked && (scope === "all" ? !same(track.style, DEFAULT_CAPTION_STYLE) : !!cue.style);
  const set = (patch: Partial<CaptionStyle>, what: string, to: string) =>
    void api.getState().edit({ type: "captionStyle", ...target, patch }, `Set the ${what} of ${where} to ${to}`, `Set caption ${what}`);
  // Where only the bundled font can be drawn (the engine), it's the one choice; a font an agent imported stays shown.
  const looks = !api.getState().unsupported("captionLook");
  const fontBlocked = api.getState().unsupported("captionFont");
  const fonts = fontBlocked ? FONTS.filter((f) => f.value === DEFAULT_CAPTION_STYLE.font) : FONTS;
  const fontOptions = fonts.some((f) => f.value === style.font) ? fonts : [...fonts, { value: style.font, label: "Imported font" }];
  const field = <T extends string>(label: string, value: T, options: Option<T>[], change: (v: T) => void, title?: string) => (
    <PropertyRow label={label} title={title}>
      <Select label={label} value={value} options={options} onChange={(v) => v !== value && change(v)} />
    </PropertyRow>
  );
  /** A field that is typed in. Of one scope: what is typed for all captions is saved for all, also when the other is chosen meanwhile. */
  const save = (patch: Partial<CaptionStyle>, what: string, to: string, { project }: { project: string | undefined }) =>
    api.getState().tryEdit({ type: "captionStyle", ...target, patch }, `Set the ${what} of ${where} to ${to}`, `Set caption ${what}`, project);
  const name = (options: Option<string>[], v: string) => options.find((o) => o.value === v)?.label ?? v;

  const cues = cuesOf(seq);
  const toggle = (key: "hidden" | "locked") => {
    const on = !track[key];
    const [did, does] = key === "hidden" ? (on ? ["Hid", "Hide"] : ["Showed", "Show"]) : on ? ["Locked", "Lock"] : ["Unlocked", "Unlock"];
    void api.getState().edit({ type: "captionTrack", patch: { [key]: on } }, `${did} captions`, `${does} captions`);
  };

  return (
    <>
      <Head picture={<Captions size={18} />} name={`Caption ${cues.findIndex((c) => c.id === cue.id) + 1} of ${cues.length}`} detail={`${tenths(cue.start, seq.fps)} to ${tenths(cue.end, seq.fps)}`}>
        <HeadSwitch of="eye" on={!!track.hidden} label={track.hidden ? "Show captions" : "Hide captions"} onClick={() => toggle("hidden")} />
        <HeadSwitch of="lock" on={!!track.locked} label={track.locked ? "Unlock captions" : "Lock captions"} onClick={() => toggle("locked")} />
        <More name="the captions">
          <MenuItem icon={track.hidden ? <Eye size={16} /> : <EyeOff size={16} />} onClick={() => toggle("hidden")}>
            {track.hidden ? "Show" : "Hide"}
          </MenuItem>
          <MenuItem icon={track.locked ? <LockOpen size={16} /> : <Lock size={16} />} onClick={() => toggle("locked")}>
            {track.locked ? "Unlock" : "Lock"}
          </MenuItem>
        </More>
      </Head>
      <Main>
        <Why onUnlock={locked ? () => toggle("locked") : undefined}>{blocked}</Why>
        <Held by={locked}>
          <p className={`${styles.words} selectable`}>{cue.text}</p>
          <Facts>
            <Fact label="Start">
              <Value>{clock(cue.start, seq.fps)}</Value>
            </Fact>
            <Fact label="End">
              <Value>{clock(cue.end, seq.fps)}</Value>
            </Fact>
          </Facts>
        </Held>
        <GroupRow seq={seq} group={cue.group} member={{ name: "the caption", cueIds: [cue.id] }} disabled={!!blocked} />
      </Main>
      <Fold id="style" title="Style" state={[name(fontOptions, style.font), name(WEIGHTS, String(style.weight)), `${style.size} px`].join(", ")}>
        <Tabs
          choice
          className={styles.choice}
          label="Style applies to"
          value={scope}
          options={[
            { value: "all", label: "All captions" },
            { value: "this", label: "Only this one" },
          ]}
          onChange={setScope}
        />
        <fieldset className={styles.plain} disabled={!!blocked}>
          {field("Font", style.font, fontOptions, (v) => set({ font: v }, "font", name(fontOptions, v)), fontBlocked ?? undefined)}
          {field("Weight", String(style.weight), WEIGHTS, (v) => set({ weight: Number(v) as CaptionStyle["weight"] }, "weight", name(WEIGHTS, v)))}
          <PropertyRow label="Size">
            <NumberField
              key={scope}
              label="Size in pixels"
              value={style.size}
              unit="px"
              disabled={!!blocked}
              {...SIZE}
              onCommit={(size, began) => save({ size }, "size", `${size} px`, began)}
            />
          </PropertyRow>
          {looks && (
            <>
              <PropertyRow label="Colour">
                <ColorField key={`color-${scope}`} color={style.color} disabled={!!blocked} onCommit={(color, began) => save({ color }, "colour", color.toUpperCase(), began)} />
              </PropertyRow>
              <PropertyRow label="Outline">
                <ColorField
                  key={`outline-${scope}`}
                  label="Outline colour"
                  color={style.outlineColor}
                  unused={!style.outline}
                  disabled={!!blocked}
                  onCommit={(outlineColor, began) => save({ outlineColor, ...(style.outline ? {} : { outline: FIRST_OUTLINE }) }, "outline colour", outlineColor.toUpperCase(), began)}
                />
                <NumberField key={scope} label="Outline in pixels" value={style.outline} unit="px" disabled={!!blocked} {...OUTLINE} onCommit={(outline, began) => save({ outline }, "outline", outline ? `${outline} px` : "none", began)} />
              </PropertyRow>
            </>
          )}
          {field<Place | typeof CUSTOM>(
            "Position",
            free ? CUSTOM : (style.position as Place),
            free ? [...POSITIONS, { value: CUSTOM, label: "Custom" }] : POSITIONS,
            (v) => v !== CUSTOM && set({ position: v }, "position", name(POSITIONS, v)),
            free ? `Its middle is at ${Math.round(free.x)}, ${Math.round(free.y)}. Ask the chat to put it elsewhere, or choose a place.` : undefined,
          )}
          {field("Behind it", style.background, BACKGROUNDS, (v) => set({ background: v }, "background", name(BACKGROUNDS, v)))}
          {!api.getState().unsupported("spokenWord") && (
            <>
              {field("Spoken word", look, LOOKS, (v) => set({ look: v }, "spoken word", name(LOOKS, v)), "How the word shows that is being said")}
              {look !== "none" && (
                <PropertyRow label={look === "box" ? "Box colour" : "Word colour"}>
                  <ColorField
                    key={`lit-${scope}`}
                    label={look === "box" ? "Colour of the box" : "Colour of the spoken word"}
                    color={litOf(style)}
                    disabled={!!blocked}
                    onCommit={(highlight, began) => save({ highlight }, "colour of the spoken word", highlight.toUpperCase(), began)}
                  />
                </PropertyRow>
              )}
            </>
          )}
        </fieldset>
        <Button
          variant="quiet"
          className={styles.end}
          disabled={!canReset}
          aria-label={`Reset style of ${where}`}
          onClick={() => void api.getState().edit({ type: "captionStyle", ...target, patch: null }, `Reset the style of ${where}`, "Reset caption style")}
        >
          Reset style
        </Button>
      </Fold>
    </>
  );
}
