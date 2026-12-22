import { useEffect, useMemo, useRef, type ReactNode } from "react";
import { Layers, Shapes, Trash2, Type } from "lucide-react";
import { Button } from "../../components/Button";
import { carriedReason, keyedReason, opacityOf, placeOf, settledOf, trimBy, wordsOf, type LayerAct } from "../../domain/layerEdits";
import { barsFor, groupsOf, type LayerBar } from "../../domain/layers";
import { formatTenths } from "../../domain/captions";
import { formatTimecode } from "../../domain/time";
import type { Id, Project, Sequence } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { LayerSwitches } from "../timeline/LayerState";
import css from "./LayerProperties.module.css";
import styles from "./PropertiesPanel.module.css";
import { NumberField, OpacitySlider, said, Stepper } from "./TransformSection";
import { FieldWhy, isTheirs, useDraft, type Began } from "./useDraft";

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

/** Whether a property has keyframes, and one at the playhead. Shown as a clip's are; changing them is the agent's for now. */
function KeysMark({ bar, property, label }: { bar: LayerBar; property: "position" | "scale" | "opacity" | "rotation"; label: string }) {
  const at = bar.layers.flatMap((l) => l.keys?.[property] ?? []);
  const here = useEditor((s) => at.includes(s.frame));
  const what = here ? `${label} has a keyframe here` : at.length ? `${label} has keyframes` : `${label} has no keyframes`;
  return (
    <span className={`${styles.diamond} ${css.mark}`} role="img" aria-label={what} title={`${what}. Ask the agent to ${at.length ? "change them" : "animate it"}.`} data-state={here ? "on" : at.length ? "animated" : undefined}>
      <span aria-hidden className={styles.diamondShape} />
    </span>
  );
}

const isText = (bar: LayerBar) => bar.layers.some((l) => l.kind === "text");

/** What a text says. Enter or leaving the field saves it, Shift and Enter starts a line; left empty, it stays as it was. */
function WordsField({ words, disabled, onCommit }: { words: string; disabled: boolean; onCommit: (v: string, began: Began<string>) => Promise<string | null> }) {
  const draft = useDraft<string, string>(words, (text, shown) => (text.trim() && text !== shown ? { value: text } : null), onCommit);
  const text = draft.text ?? words;
  return (
    <span className={css.field}>
      <textarea
        className={css.words}
        aria-label="Words"
        aria-invalid={draft.why ? true : undefined}
        rows={text.split("\n").length}
        value={text}
        disabled={disabled}
        onChange={(e) => draft.type(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            e.currentTarget.blur();
          }
          if (e.key === "Escape" && isTheirs(e)) draft.drop();
        }}
        onBlur={draft.commit}
      />
      <FieldWhy why={draft.why} />
    </span>
  );
}

/** A colour by its swatch (the system's picker, saved when it closes) or typed as #RRGGBB. */
function ColorField({ color, disabled, onCommit }: { color: string; disabled: boolean; onCommit: (v: string, began: Began<string>) => Promise<string | null> }) {
  const draft = useDraft<string, string>(color.toLowerCase(), (text, shown) => {
    const typed = text.trim().replace("#", "").toLowerCase();
    if (!typed) return null;
    const hex = `#${/^[0-9a-f]{3}$/.test(typed) ? [...typed].map((c) => c + c).join("") : typed}`;
    if (!/^#[0-9a-f]{6}$/.test(hex)) return { why: "Type a colour as six digits or letters from A to F, like #FF8800." };
    return hex === shown ? null : { value: hex };
  }, onCommit);
  const swatch = useRef<HTMLInputElement>(null);
  const left = useRef(() => {});
  left.current = draft.commit;
  // React's onChange is the picker's every move; the browser's own "change" is the one it was left with.
  useEffect(() => {
    const el = swatch.current!;
    const done = () => left.current();
    el.addEventListener("change", done);
    return () => el.removeEventListener("change", done);
  }, []);
  useEffect(() => void (swatch.current!.value = color), [color]);
  return (
    <span className={`${styles.unitField} ${css.color}`}>
      <input ref={swatch} type="color" className={css.swatch} aria-label="Pick a colour" defaultValue={color} disabled={disabled} onChange={(e) => draft.type(e.currentTarget.value.toUpperCase())} />
      <input
        type="text"
        aria-label="Colour"
        aria-invalid={draft.why ? true : undefined}
        spellCheck={false}
        value={draft.text ?? color.toUpperCase()}
        disabled={disabled}
        onChange={(e) => draft.type(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && isTheirs(e)) e.currentTarget.blur();
          if (e.key === "Escape" && isTheirs(e)) draft.drop();
        }}
        onBlur={draft.commit}
      />
      <FieldWhy why={draft.why} />
    </span>
  );
}

/** What a selected text, graphic or group is, to change by hand. */
export function LayerProperties({ project, ids }: { project: Project; ids: Id[] }) {
  const { sequence: seq } = project;
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  const path = useMemo(() => barsFor(groups, ids), [groups, ids]);
  const bar = path?.at(-1);
  if (!bar) return <p className={styles.empty}>{ids.length} layers selected.</p>;
  // A word and its group can begin with the same layer, but their keys differ: what is typed for one is that one's.
  return <BarProperties key={bar.key} seq={seq} bar={bar} parent={path!.at(-2)} />;
}

/** One bar's. A group's change is one to everything in it, as one undo. */
function BarProperties({ seq, bar, parent }: { seq: Sequence; bar: LayerBar; parent: LayerBar | undefined }) {
  const api = useEditorApi();
  const select = (b: LayerBar) => api.getState().selectLayers(b.layers.map((l) => l.id));
  const settled = settledOf(bar);
  const last = settled.at(-1)!;
  const one = !bar.items;
  const { label: name } = bar;
  const words = one ? wordsOf(bar) : undefined;
  const place = placeOf(bar);
  // A group has no scale of its own: it is always at 100 %, and what is typed makes everything in it that much bigger.
  const scale = one ? said(last.scale ?? 100) : 100;
  const opacity = said(opacityOf(bar));
  const locked = bar.layers.some((l) => l.locked);
  const blocked = api.getState().unsupported("layers") ?? (locked ? `${name} is locked.` : null);
  const noMove = carriedReason(bar, "move");
  const noScale = keyedReason(bar, "scale");
  const noOpacity = keyedReason(bar, "opacity");
  const noTurn = keyedReason(bar, "rotation");
  const ids = bar.layers.map((l) => l.id);
  const act = (what: LayerAct, done: string, undo: string, { project }: { project: string | undefined }) => api.getState().tryEdit({ type: "layers", ids, group: bar.group, act: what }, done, undo, project);
  // Where nothing was typed, the status says why.
  const now = (what: LayerAct, done: string, undo: string) => void api.getState().edit({ type: "layers", ids, group: bar.group, act: what }, done, undo);
  const trim = (edge: "start" | "end", by: number) => {
    const longer = (edge === "start") === by < 0;
    if (trimBy(bar, edge, by)) now({ do: "trim", edge, by }, `${longer ? "Extended" : "Shortened"} ${name} by 1 frame at the ${edge}`, `Trim ${name}`);
  };
  const back = blocked ? null : api.getState().layersBack(bar.layers);
  const fades = (v: number): [LayerAct, string, string] => [{ do: "opacity", to: v }, `Set Opacity on ${name} to ${v}%`, `Set Opacity on ${name}`];
  const field = (label: string, value: number, unit: "px" | "%", off: string | null, range: [least: number, most?: number] | null, set: (v: number, began: Began<number>) => Promise<string | null>) => (
    <NumberField label={`${label} in ${unit === "px" ? "pixels" : "percent"}`} value={value} unit={unit} disabled={!!(blocked ?? off)} {...(range ? { least: range[0], most: range[1] ?? Infinity } : {})} onCommit={set} />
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
          <LayerSwitches name={bar.label} bars={[bar]} group={parent} />
        </div>
      </header>
      {one && last.kind === "text" && (
        <section className={styles.section}>
          <h3 className={styles.sectionTitle}>Text</h3>
          {words !== undefined ? (
            <WordsField words={words} disabled={!!blocked} onCommit={(v, began) => act({ do: "words", words: v }, `Changed ${name} to ${v}`, `Change the words of ${name}`, began)} />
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
                  {field("Size", said(last.size), "px", noMove, [1], (v, began) => act({ do: "size", size: v }, `Set the size of ${name} to ${v} px`, `Set the size of ${name}`, began))}
                </span>
              </Row>
            )}
            {last.color && (
              <Row label="Colour">
                <ColorField color={last.color} disabled={!!blocked} onCommit={(v, began) => act({ do: "color", color: v }, `Set the colour of ${name} to ${v.toUpperCase()}`, `Set the colour of ${name}`, began)} />
              </Row>
            )}
          </dl>
        </section>
      )}
      <section className={styles.section}>
        <div className={styles.sectionHead}>
          <h3 className={styles.sectionTitle}>Transform</h3>
          <Button variant="quiet" compact disabled={!back} title={back ? "Back to how it was before your first change since the project was opened" : undefined} aria-label={`Reset Transform on ${name}`} onClick={() => back && now({ do: "restore", to: back }, `Reset Transform on ${name}`, `Reset Transform on ${name}`)}>
            Reset
          </Button>
        </div>
        <div className={styles.effectRow} title={noMove ?? undefined}>
          <span>Position</span>
          <span className={styles.fields}>
            {(["x", "y"] as const).map((axis) => (
              <span key={axis} className={styles.unitField}>
                {axis.toUpperCase()}
                {field(`Position ${axis.toUpperCase()}`, Math.round(place[axis]), "px", noMove, null, (v, began) =>
                  act({ do: "place", [axis]: v }, `Moved ${name} to ${axis.toUpperCase()} ${v} px`, `Move ${name}`, began),
                )}
              </span>
            ))}
          </span>
          <KeysMark bar={bar} property="position" label="Position" />
        </div>
        <div className={styles.effectRow} title={noScale ?? undefined}>
          <span>Scale</span>
          <span className={styles.fields}>
            <span className={styles.unitField}>
              {field("Scale", scale, "%", noScale, [0.1], (to, began) => act({ do: "scale", to }, one ? `Set Scale on ${name} to ${to}%` : `Made ${name} ${to}% of its size`, `Set Scale on ${name}`, began))}
            </span>
          </span>
          <KeysMark bar={bar} property="scale" label="Scale" />
        </div>
        <div className={styles.effectRow} title={noOpacity ?? undefined}>
          <span>Opacity</span>
          <span className={styles.fields}>
            <OpacitySlider value={opacity} disabled={!!(blocked ?? noOpacity)} onCommit={(v) => now(...fades(v))} />
            <span className={styles.unitField}>{field("Opacity", opacity, "%", noOpacity, [0, 100], (v, began) => act(...fades(v), began))}</span>
          </span>
          <KeysMark bar={bar} property="opacity" label="Opacity" />
        </div>
        {one && (!!last.turn || !!last.keys?.rotation) && (
          <div className={styles.effectRow} title={noTurn ?? undefined}>
            <span>Rotation</span>
            <span className={styles.fields}>
              <span className={styles.unitField}>
                <NumberField label="Rotation in degrees" value={said(last.turn ?? 0)} unit="°" disabled={!!(blocked ?? noTurn)} least={-180} most={180} onCommit={(v, began) => act({ do: "turn", to: v }, `Turned ${name} to ${v}°`, `Turn ${name}`, began)} />
              </span>
            </span>
            <KeysMark bar={bar} property="rotation" label="Rotation" />
          </div>
        )}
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
        <p className={styles.hint}>Trim by a frame here or drag the edges on the timeline.</p>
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
          <p className={styles.hint}>Moving, trimming or deleting the group does the same to everything in it.</p>
        </section>
      )}
      <div className={styles.actions}>
        <Button compact disabled={!!blocked} onClick={() => void api.getState().edit({ type: "removeLayers", ids: bar.layers.map((l) => l.id), group: bar.group }, `Deleted ${name}`, `Delete ${name}`)}>
          <Trash2 size={16} aria-hidden />
          Delete {bar.items ? "group" : last.kind === "text" ? "text" : "graphic"}
        </Button>
      </div>
    </>
  );
}
