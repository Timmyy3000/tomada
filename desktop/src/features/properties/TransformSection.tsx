import { minus, NumberField, said } from "../../components/NumberField";
import { PropertyRow } from "../../components/Section";
import { Slider } from "../../components/Slider";
import { framedSize, framingOf, positionAt, RANGE, rangeOf, valueAt, type NumberTarget } from "../../domain/properties";
import type { Clip, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { Diamond, KeyCard, type Animated } from "./Keys";
import { Why } from "./parts";
import styles from "./parts.module.css";

/*
 * A clip's transform with keyframes (17F). Each property has a diamond: it adds a key at the playhead, or removes the
 * one there. Position is one diamond for X and Y together. A selected key opens its card under its row. Properties and the timeline lanes share the
 * selected key (store.selectedKey). Every change is one undoable edit.
 */

const POSITION = { property: "position" } as const;
const SCALE = { property: "scale" } as const;
const ROTATION = { property: "rotation" } as const;
const OPACITY = { property: "opacity" } as const;

export function TransformSection({ project, clip, name, locked }: { project: Project; clip: Clip; name: string; /** Said by the caller. */ locked: string | null }) {
  const api = useEditorApi();
  const frame = useEditor((s) => s.frame);
  const cannot = api.getState().unsupported("value");
  const blocked = locked ?? cannot;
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
      least={(typeof f === "string" ? RANGE[f] : rangeOf(f)).min}
      most={(typeof f === "string" ? RANGE[f] : rangeOf(f)).max}
      {...(axis ? { axis } : {})}
      label={`${label} in ${{ px: "pixels", "%": "percent", "°": "degrees" }[unit]}`}
      value={now(f)}
      unit={axis ? "" : unit}
      disabled={!!blocked}
      onCommit={(v, began) => set(f, v, label, unit === "px" ? " px" : unit, began)}
    />
  );
  const row = (a: Animated, children: React.ReactNode) => (
    <>
      <PropertyRow label={a.label} keys={<Diamond clip={clip} animated={a} disabled={blocked} />}>
        {children}
      </PropertyRow>
      <KeyCard clip={clip} animated={a} fps={project.sequence.fps} disabled={blocked} />
    </>
  );

  return (
    <>
      {row(
        { target: SCALE, label: "Scale" },
        <>
          <span className={`${styles.dim} ${styles.derived}`} data-testid="scale-pixels">
            {Math.round((box.width * scale) / 100)} × {Math.round((box.height * scale) / 100)} px
          </span>
          {field(SCALE, "Scale", "%")}
        </>,
      )}
      {row(
        { target: POSITION, label: "Position" },
        <>
          {field("x", "Position X", "px", "X")}
          {field("y", "Position Y", "px", "Y")}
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
      {!locked && <Why>{cannot}</Why>}
    </>
  );
}
