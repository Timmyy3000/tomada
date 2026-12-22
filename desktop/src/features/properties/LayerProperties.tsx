import { useMemo, type ReactNode } from "react";
import { barsWith, groupsOf } from "../../domain/layers";
import { formatTimecode } from "../../domain/time";
import type { Id, Project } from "../../domain/types";
import { LayerSwitches } from "../timeline/LayerState";
import styles from "./PropertiesPanel.module.css";

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className={styles.row}>
      <dt>{label}</dt>
      <dd className="selectable">{children}</dd>
    </div>
  );
}

/** What a selected text, graphic or group is. Changing it by hand comes next; until then the agent does. */
export function LayerProperties({ project, ids }: { project: Project; ids: Id[] }) {
  const { sequence: seq } = project;
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  const layers = (seq.layers ?? []).filter((l) => ids.includes(l.id));
  const found = layers[0] && barsWith(groups, layers[0].id);
  if (!found) return <p className={styles.empty}>Select a clip to see its properties.</p>;
  const whole = layers.length === found.group.layers.length;
  const bar = whole ? found.group : found.item;
  // How it looks once it has settled: its last layer, where a word changes colour.
  const last = bar.layers.at(-1)!;
  const one = !bar.items;
  return (
    <>
      <header className={styles.header}>
        <h2 className={`${styles.name} selectable`} title={bar.label}>
          {bar.label}
        </h2>
        <span className={styles.meta}>{bar.items ? `Group of ${bar.layers.length} layers` : `${last.kind === "text" ? "Text" : "Graphic"}${whole ? "" : ` in ${found.group.label}`}`}</span>
        <div className={styles.actions}>
          <LayerSwitches name={bar.label} layers={bar.layers} group={whole ? undefined : found.group} />
        </div>
      </header>
      {one && last.kind === "text" && (
        <section className={styles.section}>
          <h3 className={styles.sectionTitle}>Text</h3>
          <dl>
            <Row label="Words">{last.words}</Row>
            {last.size !== undefined && <Row label="Size">{Math.round(last.size)} px</Row>}
            {last.color && <Row label="Colour">{last.color.toUpperCase()}</Row>}
          </dl>
        </section>
      )}
      {one && (
        <section className={styles.section}>
          <h3 className={styles.sectionTitle}>Transform</h3>
          <dl>
            <Row label="Position">
              {Math.round(last.x)}, {Math.round(last.y)} px
            </Row>
            <Row label="Opacity">{Math.round(last.opacity)}%</Row>
          </dl>
        </section>
      )}
      <section className={styles.section}>
        <h3 className={styles.sectionTitle}>Timeline</h3>
        <dl>
          <Row label="Start">{formatTimecode(bar.start, seq.fps)}</Row>
          <Row label="End">{formatTimecode(bar.end, seq.fps)}</Row>
          <Row label="Duration">{formatTimecode(bar.end - bar.start, seq.fps)}</Row>
        </dl>
        <p className={styles.hint}>Ask the agent to change it.</p>
      </section>
    </>
  );
}
