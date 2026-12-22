import { Button } from "../../components/Button";
import { minus, NumberField, said } from "../../components/NumberField";
import { Slider } from "../../components/Slider";
import { framedSize, framingOf, positionAt, valueAt, type NumberTarget } from "../../domain/properties";
import type { Clip, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { Diamond, KeyCard, type Animated } from "./Keys";
import styles from "./PropertiesPanel.module.css";

/*
 * Transform with keyframes (17F). Each property has a diamond: it adds a key at the playhead, or removes the one
 * there. Position is one diamond for X and Y together. A selected key opens a card under its row with the clip's
 * keys, previous and next, Remove and the key's incoming easing. Properties and the timeline lanes share the
 * selected key (store.selectedKey). Every change is one undoable edit.
 */

const POSITION = { property: "position" } as const;
const SCALE = { property: "scale" } as const;
const ROTATION = { property: "rotation" } as const;
const OPACITY = { property: "opacity" } as const;

export function TransformSection({ project, clip, name, locked }: { project: Project; clip: Clip; name: string; locked: boolean }) {
  const api = useEditorApi();
  const frame = useEditor((s) => s.frame);
  const blocked = api.getState().unsupported("value") ?? (locked ? `${name} is on a locked track.` : null);
  type Field = NumberTarget | "x" | "y";
  const position = positionAt(clip, frame);
  const now = (f: Field) => said(typeof f === "string" ? position[f] : valueAt(clip, f, frame));
  const set = (f: Field, value: number, label: string, unit: string, at: { frame: number; project?: string | undefined } = { frame }) =>
    api
      .getState()
      .tryEdit(
        { type: "value", clipIds: [clip.id], ...(typeof f === "string" ? { target: POSITION, axis: f } : { target: f }), value, frame: at.frame },
        `Set ${label} on ${name} to ${minus(value)}${unit}`,
        `Set ${label} on ${name}`,
        at.project,
      );
  const asset = project.media.find((m) => m.id === clip.assetId);
  const box = framedSize(project.sequence.frame, asset, framingOf(clip));
  const scale = now(SCALE);

  const field = (f: Field, label: string, unit: "px" | "%" | "°", axis?: string) => (
    <NumberField
      {...(axis ? { axis } : {})}
      label={`${label} in ${{ px: "pixels", "%": "percent", "°": "degrees" }[unit]}`}
      value={now(f)}
      unit={unit}
      disabled={!!blocked}
      onCommit={(v, began) => set(f, v, label, unit === "px" ? " px" : unit, began)}
    />
  );
  const row = (a: Animated, children: React.ReactNode) => (
    <>
      <div className={styles.effectRow}>
        <span>{a.label}</span>
        <span className={styles.fields}>{children}</span>
        <Diamond clip={clip} animated={a} disabled={blocked} />
      </div>
      <KeyCard clip={clip} animated={a} fps={project.sequence.fps} disabled={blocked} />
    </>
  );

  return (
    <section className={styles.section} aria-labelledby="props-transform">
      <div className={styles.sectionHead}>
        <h3 id="props-transform" className={styles.sectionTitle}>
          Transform
        </h3>
        <Button
          variant="quiet"
          compact
          disabled={!!blocked}
          aria-label={`Reset Transform on ${name}`}
          onClick={() => void api.getState().edit({ type: "reset", clipIds: [clip.id], section: "transform" }, `Reset Transform on ${name}`, `Reset Transform on ${name}`)}
        >
          Reset
        </Button>
      </div>
      {row(
        { target: POSITION, label: "Position" },
        <>
          {field("x", "Position X", "px", "X")}
          {field("y", "Position Y", "px", "Y")}
        </>,
      )}
      {row(
        { target: SCALE, label: "Scale" },
        <>
          {field(SCALE, "Scale", "%")}
          <span className={styles.derived} data-testid="scale-pixels">
            {Math.round((box.width * scale) / 100)} × {Math.round((box.height * scale) / 100)} px
          </span>
        </>,
      )}
      {row({ target: ROTATION, label: "Rotation" }, field(ROTATION, "Rotation", "°"))}
      {row(
        { target: OPACITY, label: "Opacity" },
        <>
          <Slider label="Opacity" valueText={`${now(OPACITY)}%`} value={now(OPACITY)} disabled={!!blocked} onCommit={(v) => void set(OPACITY, v, "Opacity", "%").then((why) => why && api.getState().notify(why))} />
          {field(OPACITY, "Opacity", "%")}
        </>,
      )}
      {blocked && <p className={styles.hint}>{blocked}</p>}
    </section>
  );
}
