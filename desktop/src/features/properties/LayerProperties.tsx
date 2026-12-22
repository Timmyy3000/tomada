import { useMemo, type ReactNode } from "react";
import { Layers, Shapes, Type } from "lucide-react";
import { barsFor, groupsOf, type Layer, type LayerBar } from "../../domain/layers";
import { formatTenths } from "../../domain/captions";
import { formatTimecode } from "../../domain/time";
import type { Id, Project } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { LayerSwitches } from "../timeline/LayerState";
import css from "./LayerProperties.module.css";
import styles from "./PropertiesPanel.module.css";

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className={styles.row}>
      <dt>{label}</dt>
      <dd className={`selectable ${css.values}`}>{children}</dd>
    </div>
  );
}
const Value = ({ children }: { children: ReactNode }) => <span className={css.value}>{children}</span>;

/** The one value all of them have. */
const shared = (layers: readonly Layer[], of: (l: Layer) => number) => (layers.every((l) => Math.round(of(l)) === Math.round(of(layers[0]!))) ? `${Math.round(of(layers[0]!))} %` : "Mixed");

const COLOURS: [name: string, r: number, g: number, b: number][] = [
  ["White", 255, 255, 255], ["Black", 0, 0, 0], ["Grey", 128, 128, 128], ["Red", 220, 38, 38], ["Orange", 255, 122, 60], ["Yellow", 250, 204, 21],
  ["Green", 34, 160, 80], ["Teal", 20, 160, 160], ["Blue", 45, 90, 230], ["Purple", 130, 80, 220], ["Pink", 235, 100, 160],
];
/** The everyday name of a colour. */
export function colourName(hex: string): string {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as [number, number, number];
  const far = (c: (typeof COLOURS)[number]) => (c[1] - r) ** 2 + (c[2] - g) ** 2 + (c[3] - b) ** 2;
  return COLOURS.reduce((best, c) => (far(c) < far(best) ? c : best))[0];
}

/** What happens to one thing and when: its layers' motion, and a word's change of colour. */
function animationOf(bar: LayerBar): { at: number; what: string }[] {
  const colors = (bar.colors ?? []).slice(1).map((c, i) => ({ at: c.at, what: `${colourName(bar.colors![i]!.color)}, then ${colourName(c.color).toLowerCase()}` }));
  const all = [...bar.layers.flatMap((l) => l.animation ?? []), ...colors].sort((a, b) => a.at - b.at);
  // Each state of a word carries the whole word's motion: said once, unless it happens again after the word's change.
  const changes = (bar.colors ?? []).slice(1).map((c) => c.at);
  return all.filter((a, i) => !all.slice(0, i).some((b) => b.what === a.what && (b.at === a.at || changes.some((c) => a.at <= c + 1))));
}

const isText = (bar: LayerBar) => bar.layers.some((l) => l.kind === "text");

/** What a selected text, graphic or group is. Values are read-only: changing them by hand comes next; until then the agent does. */
export function LayerProperties({ project, ids }: { project: Project; ids: Id[] }) {
  const api = useEditorApi();
  const { sequence: seq } = project;
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  const path = useMemo(() => barsFor(groups, ids), [groups, ids]);
  const bar = path?.at(-1);
  if (!bar) return <p className={styles.empty}>{ids.length} layers selected.</p>;
  const parent = path!.at(-2);
  const select = (b: LayerBar) => api.getState().selectLayers(b.layers.map((l) => l.id));
  // As it looks once it has settled: its last layer, where a word changes colour or a thing is drawn in steps.
  const settled = bar.layers.filter((l) => l.end === bar.end);
  const last = settled.at(-1)!;
  const one = !bar.items;
  const animation = one ? animationOf(bar) : [];
  const time = (f: number) => formatTenths(f, seq.fps);
  return (
    <>
      <header className={styles.header}>
        <h2 className={`${styles.name} selectable`} title={bar.label}>
          {bar.label}
        </h2>
        <span className={styles.meta}>
          {bar.items ? `Group · ${bar.layers.length} layers` : last.kind === "text" ? "Text" : "Graphic"} · {time(bar.start)} – {time(bar.end)}
        </span>
        {parent && (
          <button type="button" className={css.parent} onClick={() => select(parent)} title={`Select the group ${parent.label}`}>
            <Layers size={14} aria-hidden />
            <span>{parent.label}</span>
          </button>
        )}
        <div className={styles.actions}>
          <LayerSwitches name={bar.label} layers={bar.layers} group={parent} />
        </div>
      </header>
      {one && last.kind === "text" && (
        <section className={styles.section}>
          <h3 className={styles.sectionTitle}>Text</h3>
          <p className={`${css.words} selectable`}>{last.words}</p>
          <dl className={styles.list}>
            {last.size !== undefined && (
              <Row label="Size">
                <Value>{Math.round(last.size)} px</Value>
              </Row>
            )}
            {last.color && (
              <Row label="Colour">
                <Value>
                  <span className={css.swatch} style={{ background: last.color }} aria-hidden /> {last.color.toUpperCase()}
                </Value>
              </Row>
            )}
          </dl>
        </section>
      )}
      <section className={styles.section}>
        <h3 className={styles.sectionTitle}>Transform</h3>
        <dl className={styles.list}>
          <Row label="Position">
            <Value>X {Math.round(Math.min(...settled.map((l) => l.x)))} px</Value>
            <Value>Y {Math.round(Math.min(...settled.map((l) => l.y)))} px</Value>
          </Row>
          <Row label="Scale">
            <Value>{shared(settled, (l) => l.scale ?? 100)}</Value>
          </Row>
          <Row label="Opacity">
            <Value>{shared(settled, (l) => l.opacity)}</Value>
          </Row>
        </dl>
      </section>
      <section className={styles.section}>
        <h3 className={styles.sectionTitle}>Timeline</h3>
        <dl className={styles.list}>
          <Row label="Start">{formatTimecode(bar.start, seq.fps)}</Row>
          <Row label="End">{formatTimecode(bar.end, seq.fps)}</Row>
          <Row label="Duration">{formatTimecode(bar.end - bar.start, seq.fps)}</Row>
        </dl>
      </section>
      {animation.length > 0 && (
        <section className={styles.section}>
          <h3 className={styles.sectionTitle}>Animation</h3>
          <ul className={css.items} aria-label="Animation">
            {animation.map((a, i) => (
              <li key={i} className={css.item}>
                <span>{a.what}</span>
                <span className={css.when}>
                  <svg width="8" height="8" viewBox="0 0 8 8" aria-hidden>
                    <path d="M4 0 8 4 4 8 0 4Z" fill="currentColor" />
                  </svg>
                  {time(a.at)}
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {bar.items && (
        <section className={styles.section}>
          <h3 className={styles.sectionTitle}>In this group</h3>
          <ul className={css.items} aria-label="In this group">
            {[...bar.items].reverse().map((b) => {
              const Icon = isText(b) ? Type : Shapes;
              return (
                <li key={b.key}>
                  <button type="button" className={css.item} onClick={() => select(b)}>
                    <Icon size={14} aria-hidden />
                    <span>{b.label}</span>
                    {b.layers.length > 1 && <span className={css.count}>{b.layers.length}</span>}
                  </button>
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <p className={styles.hint}>Ask the agent to change {bar.items ? "the group" : "it"}.</p>
    </>
  );
}
