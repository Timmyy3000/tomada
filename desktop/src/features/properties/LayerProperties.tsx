import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Layers, Shapes, Trash2, Type } from "lucide-react";
import { Button } from "../../components/Button";
import { growAbout, keyedReason, moveBy, opacityOf, placeOf, setColor, setOpacity, setScale, setSize, setWords, settledOf, trimTo, wordsOf, type LayerChange } from "../../domain/layerEdits";
import { barsFor, groupsOf, type LayerBar } from "../../domain/layers";
import { formatTenths } from "../../domain/captions";
import { formatTimecode } from "../../domain/time";
import type { Id, Project } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { LayerSwitches } from "../timeline/LayerState";
import css from "./LayerProperties.module.css";
import styles from "./PropertiesPanel.module.css";
import { NumberField, OpacitySlider, Stepper } from "./TransformSection";

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className={styles.row}>
      <dt>{label}</dt>
      <dd className="selectable">{children}</dd>
    </div>
  );
}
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

/** What a text says. Enter or leaving the field saves it, Shift and Enter starts a line; left empty, it stays as it was. */
function WordsField({ words, disabled, onCommit }: { words: string; disabled: boolean; onCommit: (v: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null);
  const text = draft ?? words;
  return (
    <textarea
      className={css.words}
      aria-label="Words"
      rows={text.split("\n").length}
      value={text}
      disabled={disabled}
      onChange={(e) => setDraft(e.currentTarget.value)}
      onKeyDown={(e) => {
        if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
          e.preventDefault();
          e.currentTarget.blur();
        }
        if (e.key === "Escape") setDraft(null);
      }}
      onBlur={() => {
        setDraft(null);
        if (draft?.trim() && draft !== words) onCommit(draft);
      }}
    />
  );
}

/** A colour by its swatch (the system's picker, saved when it closes) or typed as #RRGGBB. */
function ColorField({ color, disabled, onCommit }: { color: string; disabled: boolean; onCommit: (v: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null);
  const swatch = useRef<HTMLInputElement>(null);
  const save = (typed: string) => {
    const hex = `#${typed.trim().replace("#", "").toLowerCase()}`;
    if (/^#[0-9a-f]{6}$/.test(hex) && hex !== color.toLowerCase()) onCommit(hex);
  };
  const saved = useRef(save);
  saved.current = save;
  // React's onChange is the picker's every move; the browser's own "change" is the one it was left with.
  useEffect(() => {
    const el = swatch.current!;
    const done = () => saved.current(el.value);
    el.addEventListener("change", done);
    return () => el.removeEventListener("change", done);
  }, []);
  useEffect(() => void (swatch.current!.value = color), [color]);
  return (
    <span className={`${styles.unitField} ${css.color}`}>
      <input ref={swatch} type="color" className={css.swatch} aria-label="Pick a colour" defaultValue={color} disabled={disabled} />
      <input
        type="text"
        aria-label="Colour"
        spellCheck={false}
        value={draft ?? color.toUpperCase()}
        disabled={disabled}
        onChange={(e) => setDraft(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") setDraft(null);
        }}
        onBlur={() => {
          setDraft(null);
          if (draft !== null) save(draft);
        }}
      />
    </span>
  );
}

const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));

/** What a selected text, graphic or group is, to change by hand. A group's change is one to everything in it, as one undo. */
export function LayerProperties({ project, ids }: { project: Project; ids: Id[] }) {
  const api = useEditorApi();
  const { sequence: seq } = project;
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  const path = useMemo(() => barsFor(groups, ids), [groups, ids]);
  const bar = path?.at(-1);
  if (!bar) return <p className={styles.empty}>{ids.length} layers selected.</p>;
  const parent = path!.at(-2);
  const select = (b: LayerBar) => api.getState().selectLayers(b.layers.map((l) => l.id));
  const settled = settledOf(bar);
  const last = settled.at(-1)!;
  const one = !bar.items;
  const { label: name } = bar;
  const words = one ? wordsOf(bar) : undefined;
  const place = placeOf(bar);
  // A group has no scale of its own: it is always at 100 %, and what is typed makes everything in it that much bigger.
  const scale = one ? Math.round(last.scale ?? 100) : 100;
  const opacity = Math.round(opacityOf(bar));
  const locked = bar.layers.some((l) => l.locked);
  const blocked = api.getState().unsupported("layers") ?? (locked ? `${name} is locked.` : null);
  const noScale = keyedReason(bar, "scale");
  const noOpacity = keyedReason(bar, "opacity");
  const change = (changes: LayerChange[], done: string, what: string) => {
    if (changes.length) void api.getState().edit({ type: "layers", changes }, done, what);
  };
  const trim = (edge: "start" | "end", by: number) => {
    const longer = (edge === "start") === by < 0;
    change(trimTo(bar, edge, bar[edge] + by).changes, `${longer ? "Extended" : "Shortened"} ${name} by 1 frame at the ${edge}`, `Trim ${name}`);
  };
  const reset = () => {
    const sized = !one || noScale || scale === 100 ? [] : setScale(bar, 100);
    const solid = noOpacity || opacity === 100 ? [] : setOpacity(bar, 100);
    const all = new Map(sized.map((c) => [c.id, c.patch]));
    for (const c of solid) all.set(c.id, { ...all.get(c.id), ...c.patch });
    change([...all].map(([id, patch]) => ({ id, patch })), `Reset Transform on ${name}`, `Reset Transform on ${name}`);
  };
  const fades = (v: number) => change(setOpacity(bar, clamp(v, 0, 100)), `Set Opacity on ${name} to ${clamp(v, 0, 100)}%`, `Set Opacity on ${name}`);
  const field = (label: string, value: number, unit: "px" | "%", off: string | null, set: (v: number) => void) => (
    <NumberField label={`${label} in ${unit === "px" ? "pixels" : "percent"}`} value={value} unit={unit} disabled={!!(blocked ?? off)} onCommit={set} />
  );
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
          {words !== undefined ? (
            <WordsField words={words} disabled={!!blocked} onCommit={(v) => change(setWords(bar, v), `Changed ${name} to ${v}`, `Change the words of ${name}`)} />
          ) : (
            <>
              <p className={`${css.words} selectable`}>{last.words}</p>
              <p className={styles.hint}>These words come in step by step. Ask the agent to change them.</p>
            </>
          )}
          <dl className={styles.list}>
            {last.size !== undefined && (
              <Row label="Size">
                <span className={styles.unitField}>
                  {field("Size", Math.round(last.size), "px", null, (v) => change(setSize(bar, Math.max(1, v)), `Set the size of ${name} to ${Math.max(1, v)} px`, `Set the size of ${name}`))}
                </span>
              </Row>
            )}
            {last.color && (
              <Row label="Colour">
                <ColorField color={last.color} disabled={!!blocked} onCommit={(v) => change(setColor(bar, v), `Set the colour of ${name} to ${v.toUpperCase()}`, `Set the colour of ${name}`)} />
              </Row>
            )}
          </dl>
        </section>
      )}
      <section className={styles.section}>
        <div className={styles.sectionHead}>
          <h3 className={styles.sectionTitle}>Transform</h3>
          <Button variant="quiet" compact disabled={!!blocked} aria-label={`Reset Transform on ${name}`} onClick={reset}>
            Reset
          </Button>
        </div>
        <div className={styles.effectRow}>
          <span>Position</span>
          <span className={styles.fields}>
            {(["x", "y"] as const).map((axis) => (
              <span key={axis} className={styles.unitField}>
                {axis.toUpperCase()}
                {field(`Position ${axis.toUpperCase()}`, Math.round(place[axis]), "px", null, (v) =>
                  change(axis === "x" ? moveBy(bar, v - place.x, 0) : moveBy(bar, 0, v - place.y), `Moved ${name} to ${axis.toUpperCase()} ${v} px`, `Move ${name}`),
                )}
              </span>
            ))}
          </span>
        </div>
        <div className={styles.effectRow} title={noScale ?? undefined}>
          <span>Scale</span>
          <span className={styles.fields}>
            <span className={styles.unitField}>
              {field("Scale", scale, "%", noScale, (v) => {
                const to = Math.max(1, v);
                change(one ? setScale(bar, to) : growAbout(bar, to / 100, place), one ? `Set Scale on ${name} to ${to}%` : `Made ${name} ${to}% of its size`, `Set Scale on ${name}`);
              })}
            </span>
          </span>
        </div>
        <div className={styles.effectRow} title={noOpacity ?? undefined}>
          <span>Opacity</span>
          <span className={styles.fields}>
            <OpacitySlider value={opacity} disabled={!!(blocked ?? noOpacity)} onCommit={fades} />
            <span className={styles.unitField}>{field("Opacity", opacity, "%", noOpacity, fades)}</span>
          </span>
        </div>
        {[blocked, noScale, noOpacity].filter(Boolean).map((why) => (
          <p key={why} className={styles.hint}>
            {why}
          </p>
        ))}
      </section>
      <section className={styles.section}>
        <h3 className={styles.sectionTitle}>Timeline</h3>
        <dl className={styles.list}>
          <Row label="Start">
            <Stepper label="Start" value={formatTimecode(bar.start, seq.fps)} disabled={!!blocked} onStep={(d) => trim("start", d)} />
          </Row>
          <Row label="End">
            <Stepper label="End" value={formatTimecode(bar.end, seq.fps)} disabled={!!blocked} onStep={(d) => trim("end", d)} />
          </Row>
          <Row label="Duration">
            <span className={styles.tc}>{formatTimecode(bar.end - bar.start, seq.fps)}</span>
          </Row>
        </dl>
        <p className={styles.hint}>{one ? "Trim by a frame here or drag the edges on the timeline." : "Moving, trimming or deleting the group does the same to everything in it."}</p>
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
          <p className={styles.hint}>Ask the agent to change the animation.</p>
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
      <div className={styles.actions}>
        <Button compact disabled={!!blocked} onClick={() => void api.getState().edit({ type: "removeLayers", ids: bar.layers.map((l) => l.id) }, `Deleted ${name}`, `Delete ${name}`)}>
          <Trash2 size={16} aria-hidden />
          Delete {bar.items ? "group" : last.kind === "text" ? "text" : "graphic"}
        </Button>
      </div>
    </>
  );
}
