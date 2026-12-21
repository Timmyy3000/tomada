import { useState } from "react";
import { Button } from "../../components/Button";
import { Select, type Option } from "../../components/Select";
import { DEFAULT_CAPTION_STYLE, styleOf } from "../../domain/captions";
import { formatCompact } from "../../domain/time";
import type { CaptionStyle, Cue, Sequence } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import styles from "../properties/PropertiesPanel.module.css";

const FONTS: Option<string>[] = ["DM Sans", "Manrope"].map((f) => ({ value: f, label: f }));
const WEIGHTS: Option<string>[] = [
  { value: "400", label: "Regular" },
  { value: "500", label: "Medium" },
  { value: "600", label: "Semibold" },
  { value: "700", label: "Bold" },
];
const SIZES: Option<string>[] = [48, 56, 64, 72, 84, 96].map((n) => ({ value: String(n), label: `${n} px` }));
const POSITIONS: Option<CaptionStyle["position"]>[] = [
  { value: "bottom", label: "Bottom centre" },
  { value: "middle", label: "Middle centre" },
  { value: "top", label: "Top centre" },
];
const BACKGROUNDS: Option<CaptionStyle["background"]>[] = [
  { value: "none", label: "None" },
  { value: "box", label: "Box" },
];
const same = (a: CaptionStyle, b: CaptionStyle) => (Object.keys(a) as (keyof CaptionStyle)[]).every((k) => a[k] === b[k]);

/** 18F: Caption style for all captions or the selected one, each with its own Reset. Sizes are project pixels. */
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
    <div className={styles.row} title={title}>
      <span className={styles.rowLabel}>{label}</span>
      <Select label={label} className={styles.styleSelect ?? ""} value={value} options={options} onChange={(v) => v !== value && change(v)} />
    </div>
  );
  const name = (options: Option<string>[], v: string) => options.find((o) => o.value === v)?.label ?? v;

  return (
    <section className={styles.section} aria-labelledby="props-captions" title={blocked ?? undefined}>
      <div className={styles.sectionHead}>
        <h3 id="props-captions" className={styles.captionTitle}>
          Caption style
        </h3>
        <Button
          variant="quiet"
          compact
          disabled={!canReset}
          aria-label={`Reset the style of ${where}`}
          onClick={() =>
            void api.getState().edit({ type: "captionStyle", ...(scope === "this" ? { cueId: cue.id } : {}), patch: null }, `Reset the style of ${where}`, "Reset caption style")
          }
        >
          Reset
        </Button>
      </div>
      <div className={styles.segments} style={{ gridTemplateColumns: "1fr 1fr" }} role="radiogroup" aria-label="Style applies to">
        {(
          [
            ["all", "All captions"],
            ["this", "This caption"],
          ] as const
        ).map(([id, label]) => (
          <button key={id} type="button" role="radio" aria-checked={scope === id} className={styles.segment} onClick={() => setScope(id)}>
            {label}
          </button>
        ))}
      </div>
      <fieldset className={styles.plain} disabled={!!blocked}>
        {field("Font", style.font, fontOptions, (v) => set({ font: v }, "font", name(fontOptions, v)), fontBlocked ?? undefined)}
        {field("Weight", String(style.weight), WEIGHTS, (v) => set({ weight: Number(v) as CaptionStyle["weight"] }, "weight", name(WEIGHTS, v)))}
        {field("Size", String(style.size), SIZES, (v) => set({ size: Number(v) }, "size", `${v} px`))}
        {field("Position", style.position, POSITIONS, (v) => set({ position: v }, "position", name(POSITIONS, v)))}
        {field("Background", style.background, BACKGROUNDS, (v) => set({ background: v }, "background", name(BACKGROUNDS, v)))}
      </fieldset>
    </section>
  );
}
