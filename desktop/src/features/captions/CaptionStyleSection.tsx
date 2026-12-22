import { useState } from "react";
import { Captions, Eye, EyeOff, Lock, LockOpen } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { PropertyRow } from "../../components/Section";
import { Select, type Option } from "../../components/Select";
import { Tabs } from "../../components/Tabs";
import { cuesOf, DEFAULT_CAPTION_STYLE, formatTenths, styleOf } from "../../domain/captions";
import { formatCompact } from "../../domain/time";
import type { CaptionStyle, Cue, Sequence } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { Fold, Head, Main, Why } from "../properties/parts";
import styles from "../properties/parts.module.css";

const FONTS: Option<string>[] = ["DM Sans", "Manrope"].map((f) => ({ value: f, label: f }));
const WEIGHTS: Option<string>[] = [
  { value: "400", label: "Regular" },
  { value: "500", label: "Medium" },
  { value: "600", label: "Semibold" },
  { value: "700", label: "Bold" },
];
const SIZES: Option<string>[] = [48, 56, 64, 72, 84, 96].map((n) => ({ value: String(n), label: `${n} px` }));
const POSITIONS: Option<CaptionStyle["position"]>[] = [
  { value: "bottom", label: "Bottom" },
  { value: "middle", label: "Middle" },
  { value: "top", label: "Top" },
];
const BACKGROUNDS: Option<CaptionStyle["background"]>[] = [
  { value: "none", label: "Nothing" },
  { value: "box", label: "A box" },
];
const same = (a: CaptionStyle, b: CaptionStyle) => (Object.keys(a) as (keyof CaptionStyle)[]).every((k) => a[k] === b[k]);

/** 18F: a caption, and the style of all captions or of this one, each with its own Reset. Sizes are project pixels. */
export function CaptionStyleSection({ seq, cue }: { seq: Sequence; cue: Cue }) {
  const api = useEditorApi();
  const [scope, setScope] = useState<"all" | "this">("all");
  const track = seq.captions!;
  const style = scope === "all" ? track.style : styleOf(track, cue);
  const where = scope === "all" ? "all captions" : `the caption at ${formatCompact(cue.start, seq.fps)}`;
  const locked = track.locked ? "The captions track is locked." : null;
  const blocked = locked ?? api.getState().unsupported("captionStyle");
  const canReset = !blocked && (scope === "all" ? !same(track.style, DEFAULT_CAPTION_STYLE) : !!cue.style);
  const set = (patch: Partial<CaptionStyle>, what: string, to: string) =>
    void api.getState().edit({ type: "captionStyle", ...(scope === "this" ? { cueId: cue.id } : {}), patch }, `Set the ${what} of ${where} to ${to}`, `Set caption ${what}`);
  // Where only the bundled font can be drawn (the engine), it's the one choice; a font an agent imported stays shown.
  const fontBlocked = api.getState().unsupported("captionFont");
  const fonts = fontBlocked ? FONTS.filter((f) => f.value === DEFAULT_CAPTION_STYLE.font) : FONTS;
  const fontOptions = fonts.some((f) => f.value === style.font) ? fonts : [...fonts, { value: style.font, label: "Imported font" }];
  const field = <T extends string>(label: string, value: T, options: Option<T>[], change: (v: T) => void, title?: string) => (
    <PropertyRow label={label} title={title}>
      <Select label={label} value={value} options={options} onChange={(v) => v !== value && change(v)} />
    </PropertyRow>
  );
  const name = (options: Option<string>[], v: string) => options.find((o) => o.value === v)?.label ?? v;

  const cues = cuesOf(seq);
  const toggle = (key: "hidden" | "locked") => {
    const on = !track[key];
    const [did, does] = key === "hidden" ? (on ? ["Hid", "Hide"] : ["Showed", "Show"]) : on ? ["Locked", "Lock"] : ["Unlocked", "Unlock"];
    void api.getState().edit({ type: "captionTrack", patch: { [key]: on } }, `${did} captions`, `${does} captions`);
  };

  return (
    <>
      <Head picture={<Captions size={18} />} name={`Caption ${cues.findIndex((c) => c.id === cue.id) + 1} of ${cues.length}`} detail={`${formatTenths(cue.start, seq.fps)} to ${formatTenths(cue.end, seq.fps)}`}>
        <IconButton label={track.hidden ? "Show captions" : "Hide captions"} aria-pressed={!!track.hidden} onClick={() => toggle("hidden")}>
          {track.hidden ? <EyeOff size={16} /> : <Eye size={16} />}
        </IconButton>
        <IconButton label={track.locked ? "Unlock captions" : "Lock captions"} aria-pressed={!!track.locked} onClick={() => toggle("locked")}>
          {track.locked ? <Lock size={16} /> : <LockOpen size={16} />}
        </IconButton>
      </Head>
      <Main>
        <p className={`${styles.words} selectable`}>{cue.text}</p>
        <Why onUnlock={locked ? () => toggle("locked") : undefined}>{blocked}</Why>
      </Main>
      <Fold id="style" title="Style" state={[name(fontOptions, style.font), name(WEIGHTS, String(style.weight)), `${style.size} px`].join(", ")}>
        <Tabs
          choice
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
          {field("Size", String(style.size), SIZES, (v) => set({ size: Number(v) }, "size", `${v} px`))}
          {field("Position", style.position, POSITIONS, (v) => set({ position: v }, "position", name(POSITIONS, v)))}
          {field("Behind it", style.background, BACKGROUNDS, (v) => set({ background: v }, "background", name(BACKGROUNDS, v)))}
        </fieldset>
        <Button
          variant="quiet"
          className={styles.end}
          disabled={!canReset}
          aria-label={`Reset style of ${where}`}
          onClick={() => void api.getState().edit({ type: "captionStyle", ...(scope === "this" ? { cueId: cue.id } : {}), patch: null }, `Reset the style of ${where}`, "Reset caption style")}
        >
          Reset style
        </Button>
      </Fold>
    </>
  );
}
