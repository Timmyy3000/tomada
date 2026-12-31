import { Fragment, useMemo } from "react";
import { Eye, EyeOff, Layers, Lock, LockOpen, RotateCcw, Trash2 } from "lucide-react";
import { Button } from "../../components/Button";
import { KeyDiamond } from "../../components/KeyDiamond";
import { LayerIcon, mainly, whatMainly } from "../../components/LayerIcon";
import { MenuItem, MenuSeparator } from "../../components/Menu";
import { minus, NumberField, said } from "../../components/NumberField";
import { PropertyRow } from "../../components/Section";
import { Select } from "../../components/Select";
import { Slider } from "../../components/Slider";
import { Tabs } from "../../components/Tabs";
import type { Began } from "../../components/useDraft";
import { carriedReason, filledReason, keyedReason, opacityOf, placeOf, settledOf, trimBy, wordsOf, type LayerAct } from "../../domain/layerEdits";
import { arrivalsOf, spread, wordsIn } from "../../domain/arrivals";
import { MOST, readNumber, written, type Count, type Separator } from "../../domain/count";
import { barsFor, BLENDS, graphPlace, groupsOf, isGraph, type Blend, type Layer, type LayerBar } from "../../domain/layers";
import { lostSays, momentsOn } from "../../domain/moments";
import type { Frames, Id, Project, Sequence } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { useLayerState } from "../timeline/LayerState";
import css from "./LayerProperties.module.css";
import { clock, Fact, Fold, Head, HeadSwitch, Held, Item, Items, Main, More, seconds, tenths, Times, Value, Why } from "./parts";
import { materialName, SceneParts } from "./SceneParts";
import { FollowsRow, HeldRow } from "./FollowsRow";
import { GroupRow } from "./GroupRow";
import { AroundFields, ColorField, WordsField } from "./TextFields";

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

/** The colours keys go through, in words: "Red, then blue", or the first and last of many keys. */
function throughColours(colors: readonly string[]): string {
  const names = colors.map(colourName).filter((n, i, all) => n !== all[i - 1]);
  if (names.length === 1) return new Set(colors.map((c) => c.toLowerCase())).size === 1 ? names[0]! : `Shades of ${names[0]!.toLowerCase()}`;
  return names.length > 3 ? `${colors.length} keyframes, ${names[0]!.toLowerCase()} to ${names.at(-1)!.toLowerCase()}` : names.map((n, i) => (i ? n.toLowerCase() : n)).join(", then ");
}

/** What happens to one thing and when: its layers' motion, and a word's change of colour. */
function animationOf(bar: LayerBar): { at: number; what: string }[] {
  const colors = (bar.colors ?? []).slice(1).map((c, i) => ({ at: c.at, what: `${colourName(bar.colors![i]!.until ?? bar.colors![i]!.color)}, then ${colourName(c.color).toLowerCase()}` }));
  const all = [...bar.layers.flatMap((l) => l.animation ?? []), ...colors].sort((a, b) => a.at - b.at);
  // Each state of a word carries the whole word's motion: said once, unless it happens again after the word's change.
  const changes = (bar.colors ?? []).slice(1).map((c) => c.at);
  return all.filter((a, i) => !all.slice(0, i).some((b) => b.what === a.what && (b.at === a.at || changes.some((c) => a.at <= c + 1))));
}

/** A mark where a property has keyframes, filled at one of them; changing them is the agent's for now. */
function KeysMark({ bar, property, label }: { bar: LayerBar; property: "position" | "scale" | "opacity" | "rotation" | "color"; label: string }) {
  const at = bar.layers.flatMap((l) => l.keys?.[property] ?? []);
  const here = useEditor((s) => at.includes(s.frame));
  if (!at.length) return null;
  const what = here ? `${label} has a keyframe here` : `${label} has keyframes`;
  return <KeyDiamond label={what} title={`${what}. Ask the chat to change them.`} state={here ? "on" : "animated"} />;
}

const isWords = (bar: LayerBar) => bar.layers.every((l) => l.kind === "text");
const iconOf = (bar: LayerBar, size: number) => <LayerIcon of={mainly(bar.layers)} size={size} />;

/** What a selected text, graphic or group is, to change by hand. */
export function LayerProperties({ project, ids }: { project: Project; ids: Id[] }) {
  const { sequence: seq } = project;
  const groups = useMemo(() => groupsOf(seq.layers ?? [], seq.fps), [seq.layers, seq.fps]);
  const key = useEditor((s) => s.selectedLayerBar);
  const path = useMemo(() => barsFor(groups, ids, key), [groups, ids, key]);
  const bar = path?.at(-1);
  if (!bar) {
    const layers = (seq.layers ?? []).filter((l) => ids.includes(l.id));
    const name = `${layers.length} layers selected`;
    if (!layers.length) return null;
    return (
      <Head picture={<Layers size={18} />} name={name} detail={`${tenths(Math.min(...layers.map((l) => l.start)), seq.fps)} to ${tenths(Math.max(...layers.map((l) => l.end)), seq.fps)}`}>
        <Switches name={name} bars={layers.map((l) => ({ key: l.id, label: "", start: l.start, end: l.end, layers: [l] }))} />
      </Head>
    );
  }
  // A word and its group can begin with the same layer, but their keys differ: what is typed for one is that one's.
  return <BarProperties key={bar.key} seq={seq} media={project.media} bar={bar} parent={path!.at(-2)} />;
}

/** The eye and lock of these layers. */
function Switches({ name, bars, group }: { name: string; bars: readonly LayerBar[]; group?: LayerBar | undefined }) {
  const { hidden, locked } = useLayerState(name, bars, group);
  return (
    <>
      <HeadSwitch of="eye" on={hidden.now} label={hidden.label} title={hidden.title} disabled={!!hidden.why} onClick={hidden.toggle} />
      <HeadSwitch of="lock" on={locked.now} label={locked.label} title={locked.title} disabled={!!locked.why} onClick={locked.toggle} />
    </>
  );
}

/** Ten thousand, as each separator writes it. */
const THOUSANDS = (["none", "comma", "point", "space"] as const).map((separator) => ({ value: separator, label: written(10_000, { decimals: 0, separator }) }));

const ARRIVE = [{ value: "at once", label: "All at once" }, { value: "by word", label: "Word by word" }] as const;

/** Whether a text's words arrive together or one by one, and when each does. Their times are dragged on the timeline. */
function WordsSection({ id, layer, fps, disabled, onArrive }: { id: string; layer: Layer; fps: number; disabled: boolean; onArrive: (times: Frames[]) => void }) {
  const api = useEditorApi();
  const words = wordsIn(layer);
  const at = arrivalsOf(layer);
  const when = (t: Frames) => layer.start + Math.round(t);
  /** The one that came last. */
  const on = useEditor((s) => (at && layer.start <= s.frame && s.frame < layer.end ? at.reduce((best, t, i) => (when(t) <= s.frame && (best < 0 || t >= at[best]!) ? i : best), -1) : -1));
  return (
    <Fold id={id} title="Words" state={at ? `One by one, ${Number(((Math.max(...at) - Math.min(...at)) / fps).toFixed(1))} s` : "All at once"}>
      <Tabs choice label="How the words arrive" className={css.arrive} value={at ? "by word" : "at once"} options={[...ARRIVE]} disabled={disabled} onChange={(v) => onArrive(v === "at once" ? [] : spread(words.length, layer.end - layer.start, fps))} />
      {at && (
        <Items label="Words">
          {words.map((w, i) => (
            <Item key={i} name={w} detail={clock(when(at[i]!), fps)} now={i === on} onClick={() => api.getState().seek(when(at[i]!))} />
          ))}
        </Items>
      )}
    </Fold>
  );
}

/** From where to where a number counts, for how long, and how it is written. */
function CountSection({ count: c, fps, most, disabled, set }: { count: Count; fps: number; most: number; disabled: boolean; set: (set: Partial<Count>, what: string, began?: { project: string | undefined }) => Promise<string | null> }) {
  // One that stood still begins to count: over two seconds, or as long as it is on.
  const begins = c.takes ? {} : { takes: Math.max(1, Math.min(Math.round(2 * fps), most)) };
  const span = Number((c.takes / fps).toFixed(2));
  const value = { unit: "", disabled, least: -MOST, most: MOST, decimals: 6, read: (text: string) => readNumber(text, c.separator) };
  return (
    <Fold id="inside" title="Counts" state={c.takes ? `${written(c.from, c)} to ${written(c.to, c)} in ${span} s` : `Stands at ${written(c.to, c)}`}>
      <PropertyRow label="From">
        <NumberField label="From" value={c.from} {...value} onCommit={(from, began) => set({ from, ...begins }, "Set where it counts from", began)} />
      </PropertyRow>
      <PropertyRow label="To">
        <NumberField label="To" value={c.to} {...value} onCommit={(to, began) => set({ to, ...begins }, "Set where it counts to", began)} />
      </PropertyRow>
      <PropertyRow label="Takes">
        <NumberField label="Takes in seconds" value={span} unit="s" disabled={disabled} least={Number((1 / fps).toFixed(2))} most={Number((most / fps).toFixed(2))} decimals={2} onCommit={(s, began) => set({ takes: Math.max(1, Math.round(s * fps)) }, "Set how long it counts", began)} />
      </PropertyRow>
      <PropertyRow label="Decimals">
        <NumberField label="Decimals" value={c.decimals} unit="" disabled={disabled} least={0} most={6} onCommit={(d, began) => set({ decimals: Math.round(d) }, "Set the decimals", began)} />
      </PropertyRow>
      <PropertyRow label="Thousands">
        {disabled ? (
          <Value>{THOUSANDS.find((o) => o.value === c.separator)!.label}</Value>
        ) : (
          <Select<Separator> label="Thousands" className={css.thousands!} value={c.separator} options={THOUSANDS} onChange={(separator) => void set({ separator }, "Set the separator")} />
        )}
      </PropertyRow>
    </Fold>
  );
}

/** One bar's. A group's change is one to everything in it, as one undo. */
function BarProperties({ seq, media, bar, parent }: { seq: Sequence; media: Project["media"]; bar: LayerBar; parent: LayerBar | undefined }) {
  const api = useEditorApi();
  const select = (b: LayerBar) => api.getState().selectLayers(b.layers.map((l) => l.id), b.key);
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
  const state = useLayerState(name, [bar], parent);
  const blocked = api.getState().unsupported("layers") ?? (locked ? "Locked, so nothing here can change." : null);
  const noMove = carriedReason(bar, "move");
  const noSize = carriedReason(bar, "size");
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
  const field = (label: string, value: number, unit: "px" | "%", off: string | null, range: [least: number, most?: number] | null, set: (v: number, began: Began<number>) => Promise<string | null>, axis?: string) => (
    <NumberField {...(axis ? { axis } : {})} label={`${label} in ${unit === "px" ? "pixels" : "percent"}`} value={value} unit={axis ? "" : unit} disabled={!!(blocked ?? off)} {...(range ? { least: range[0], most: range[1] ?? Infinity } : {})} onCommit={set} />
  );
  const animation = one ? animationOf(bar) : [];
  const text = one && last.kind === "text";
  const noColor = text && last.colors ? keyedReason(bar, "color") : null;
  const count = text ? last.count : undefined;
  const setCount = (set: Partial<Count>, what: string, { project }: { project?: string | undefined } = {}) => act({ do: "count", set }, `${what} on ${name}`, `Change ${name}`, { project });
  const turn = said(last.turn ?? 0);
  // A line of words: what it says comes first, as for a word. Anything else is a drawing, or has one in it.
  const line = !!bar.items?.every(isWords);
  const wordy = text || line;
  const kind = line ? `${bar.items!.length} words` : isGraph(bar.layers) ? "Graph" : bar.items ? `${bar.layers.length} layers` : count ? "Number" : whatMainly(bar.layers);
  /** A 3D scene and the like: no place or size of its own. */
  const full = one && filledReason(bar);
  /** What is set on it as a group of the project. */
  const own = bar.group === undefined ? undefined : seq.layerGroups?.find((g) => g.path === bar.group);
  const holds = full ? "In the 3D scene" : "Poses";
  const lost = lostSays(seq.moments, [...bar.layers.flatMap(momentsOn), ...(own?.tied ?? []).map((t) => t.moment)]);
  const begins = one ? bar.layers.find((l) => l.start === bar.start)?.startsOn : undefined;
  const ends = one ? bar.layers.find((l) => l.end === bar.end)?.endsOn : undefined;
  // It ends there again once that is after its start; until then it is as long as it was.
  const early = !!ends && seq.moments?.some((m) => m.id === ends.moment && m.at + ends.by <= bar.start);
  const hangs = (on: { moment: Id; by: number }) => `${on.moment}${on.by ? `, ${seconds(Math.abs(on.by), seq.fps)} ${on.by > 0 ? "after" : "before"}` : ""}`;
  /** In a line, the word that came on last. */
  const on = useEditor((s) => (line ? bar.items!.filter((b) => b.start <= s.frame && s.frame < b.end).sort((a, b) => b.start - a.start)[0]?.key : undefined));
  /** Why a row can't change, once for all rows it is true of, and only where nothing above has said it. */
  const reasons = (...of: (string | false | null)[]) => !blocked && [...new Set(of)].map((why) => why && <Why key={why}>{why}</Why>);

  const groupRow = <GroupRow seq={seq} group={last.part === undefined ? undefined : last.group} member={{ name, layerIds: ids, group: bar.group }} disabled={!!blocked} />;

  /** Held in a 3D scene as one: by itself, or as the group that is. Its own place doesn't count then. */
  const heldIn = own?.holds ?? (one || bar.layers.every((l) => l.holds?.group) ? last.holds : undefined);
  const alone = !!heldIn && (!!own?.holds || last.holds?.group === undefined);
  // A graph whose parts were moved apart has no place to tell.
  const positionRow = !alone && (!isGraph(bar.layers) || graphPlace(bar.layers)) && (
    <PropertyRow label="Position" title={noMove ?? undefined} keys={<KeysMark bar={bar} property="position" label="Position" />}>
      {(["x", "y"] as const).map((axis) => (
        <Fragment key={axis}>
          {field(
            `Position ${axis.toUpperCase()}`,
            Math.round(place[axis]),
            "px",
            noMove,
            null,
            (v, began) => act({ do: "place", [axis]: v }, `Moved ${name} to ${axis.toUpperCase()} ${v} px`, `Move ${name}`, began),
            axis.toUpperCase(),
          )}
        </Fragment>
      ))}
    </PropertyRow>
  );
  const scaleRow = (
    <PropertyRow label="Scale" title={noScale ?? undefined} keys={<KeysMark bar={bar} property="scale" label="Scale" />}>
      {field("Scale", scale, "%", noScale, [0.1], (to, began) => act({ do: "scale", to }, one ? `Set Scale on ${name} to ${to}%` : `Made ${name} ${to}% of its size`, `Set Scale on ${name}`, began))}
    </PropertyRow>
  );
  const rotationRow = one && (
    <PropertyRow label="Rotation" title={noTurn ?? undefined} keys={<KeysMark bar={bar} property="rotation" label="Rotation" />}>
      <NumberField label="Rotation in degrees" value={turn} unit="°" disabled={!!(blocked ?? noTurn)} least={-180} most={180} onCommit={(v, began) => act({ do: "turn", to: v }, `Turned ${name} to ${v}°`, `Turn ${name}`, began)} />
    </PropertyRow>
  );
  const opacityRow = (
    <PropertyRow label="Opacity" title={noOpacity ?? undefined} keys={<KeysMark bar={bar} property="opacity" label="Opacity" />}>
      <Slider label="Opacity" valueText={`${opacity}%`} value={opacity} disabled={!!(blocked ?? noOpacity)} onCommit={(v) => now(...fades(v))} />
      {field("Opacity", opacity, "%", noOpacity, [0, 100], (v, began) => act(...fades(v), began))}
    </PropertyRow>
  );
  const blend = last.blend ?? "normal";
  // One that only a newer Tomada knows is named, and stays until another is chosen.
  const blends = BLENDS.some((b) => b.value === blend) ? BLENDS : [...BLENDS, { value: blend as Blend, label: blend.replace(/_/g, " ").replace(/^./, (c) => c.toUpperCase()) }];
  const blendRow = one && !api.getState().unsupported("blend") && (
    <PropertyRow label="Blend">
      {blocked ? (
        <Value>{blends.find((b) => b.value === blend)!.label}</Value>
      ) : (
        <Select<Blend> label="Blend" value={blend as Blend} options={blends} onChange={(to) => now({ do: "blend", to }, `Set Blend on ${name} to ${blends.find((b) => b.value === to)!.label}`, `Set Blend on ${name}`)} />
      )}
    </PropertyRow>
  );
  // Only of what is in there: a drawing's scale and opacity are on top.
  const changed = [wordy && scale !== 100 && `scale ${scale}%`, one && turn && `turned ${minus(turn)}°`, wordy && opacity !== 100 && `opacity ${opacity}%`].filter(Boolean).join(", ");

  return (
    <>
      <Head picture={isGraph(bar.layers) ? <LayerIcon of={bar.layers} size={18} /> : line || !bar.items ? iconOf(bar, 18) : <Layers size={18} />} name={name} detail={`${kind}, ${tenths(bar.start, seq.fps)} to ${tenths(bar.end, seq.fps)}`}>
        <Switches name={name} bars={[bar]} group={parent} />
        <More name={name}>
          <MenuItem
            icon={<RotateCcw size={16} />}
            reason={blocked ?? (back ? null : "Nothing here was changed by hand since the project was opened.")}
            title={back ? "Back to how it was before your first change since the project was opened" : undefined}
            onClick={() => back && now({ do: "restore", to: back }, `Reset Transform on ${name}`, `Reset Transform on ${name}`)}
          >
            Reset transform
          </MenuItem>
          <MenuSeparator />
          {([["hidden", state.hidden.now === true ? Eye : EyeOff], ["locked", state.locked.now === true ? LockOpen : Lock]] as const).map(([key, Icon]) => (
            <MenuItem key={key} icon={<Icon size={16} />} reason={state[key].why} onClick={state[key].toggle}>
              {state[key].verb}
            </MenuItem>
          ))}
          <MenuSeparator />
          <MenuItem icon={<Trash2 size={16} />} danger keys="Del" reason={blocked} onClick={() => void api.getState().edit({ type: "removeLayers", ids, group: bar.group }, `Deleted ${name}`, `Delete ${name}`)}>
            Delete {bar.items ? "group" : kind === "3D scene" ? kind : count ? "text" : kind.toLowerCase()}
          </MenuItem>
        </More>
      </Head>
      <Main>
        <Why onUnlock={locked && !state.locked.why ? state.locked.toggle : undefined}>{blocked}</Why>
        <Why warns>{lost}</Why>
        <Held by={locked}>
          {text &&
            (count ? (
              <AroundFields count={count} disabled={!!blocked} onCommit={(set, began) => setCount(set, "Changed the words", began)} />
            ) : words !== undefined ? (
              <WordsField words={words} disabled={!!blocked} onCommit={(v, began) => act({ do: "words", words: v }, `Changed ${name} to ${v}`, `Change the words of ${name}`, began)} />
            ) : (
              <>
                <p className={`${css.words} selectable`}>{last.words}</p>
                <Why>These words come in step by step. Ask the chat to change them.</Why>
              </>
            ))}
          {text && last.size !== undefined && (
            <PropertyRow label="Size" title={noSize ?? undefined}>
              {field("Size", said(last.size), "px", noSize, [1], (v, began) => act({ do: "size", size: v }, `Set the size of ${name} to ${v} px`, `Set the size of ${name}`, began))}
            </PropertyRow>
          )}
          {text && last.color && (
            <PropertyRow label="Colour" title={noColor ?? undefined} keys={<KeysMark bar={bar} property="color" label="Colour" />}>
              {last.colors ? (
                <Value>{throughColours(last.colors)}</Value>
              ) : (
                <ColorField color={last.color} disabled={!!blocked} onCommit={(v, began) => act({ do: "color", color: v }, `Set the colour of ${name} to ${v.toUpperCase()}`, `Set the colour of ${name}`, began)} />
              )}
            </PropertyRow>
          )}
          {!wordy && opacityRow}
          {!wordy && !full && scaleRow}
          {!full && positionRow}
          {heldIn && <HeldRow seq={seq} scene={heldIn.scene} withGroup={!alone} disabled={!!blocked} onLetGo={() => now({ do: "letGo" }, `Let ${name} go. It’s back where it was before`, `Let go of ${name}`)} />}
          {!wordy && blendRow}
          {groupRow}
          {reasons(...(wordy ? [!alone && noMove, noColor] : [noOpacity, noScale, !alone && noMove]))}
          <FollowsRow project={{ sequence: seq, media }} of={own ? own.follows : one ? last.follows : undefined} />
          {parent && (
            <PropertyRow label="Group">
              <Button variant="quiet" className={css.parent} title={`Select the group ${parent.label}`} onClick={() => select(parent)}>
                <span>{parent.label}</span>
              </Button>
            </PropertyRow>
          )}
        </Held>
      </Main>
      <Held by={locked}>
        {count && <CountSection count={count} fps={seq.fps} most={bar.end - bar.start} disabled={!!blocked} set={setCount} />}
        {text && bar.layers.length === 1 && wordsIn(last).length > 1 && (
          <WordsSection
            id={count ? "words" : "inside"}
            layer={last}
            fps={seq.fps}
            disabled={!!blocked}
            onArrive={(times) => now({ do: "arrive", times }, times.length ? `The words of ${name} arrive one by one` : `The words of ${name} arrive all at once`, `Change how the words of ${name} arrive`)}
          />
        )}
        {bar.items && (
          <Fold id="inside" title={line ? "Words" : "In this group"} state={`${bar.items.length}`}>
            <Items label={line ? "Words" : "In this group"}>
              {[...bar.items].reverse().map((b) => (
                <Item key={b.key} icon={line ? undefined : iconOf(b, 15)} name={b.label} detail={clock(b.start, seq.fps)} now={b.key === on} onClick={() => select(b)} />
              ))}
            </Items>
          </Fold>
        )}
        {one && last.parts && (
          <Fold id="inside" title={holds} state={`${last.parts.length}`}>
            {last.kind === "scene" ? (
              <SceneParts
                label={holds}
                project={api.getState().project!.id}
                layer={last.id}
                parts={last.parts}
                media={media}
                fps={seq.fps}
                disabled={!!blocked}
                onSet={(part, set, began) => {
                  const file = "video" in set && (media.find((m) => m.id === set.video)?.name ?? "another file");
                  const what = "material" in set ? `${materialName(set.material, 40)} of ${part.name}` : part.name;
                  return act({ do: "part", part: part.id!, set }, file ? `Put ${file} on ${part.name}` : `Set the colour of ${what} to ${(set as { color: string }).color.toUpperCase()}`, file ? `Change the video on ${part.name}` : `Set the colour of ${what}`, began ?? { project: api.getState().project!.id });
                }}
              />
            ) : (
              <Items label={holds}>
                {last.parts.map((p) => (
                  <Item key={p.name} name={p.name} />
                ))}
              </Items>
            )}
          </Fold>
        )}
        {one && last.effects && (
          <Fold id="layer-effects" title="Effects" state={last.effects.length === 1 ? last.effects[0]!.name : `${last.effects.length}`}>
            <Items label="Effects">
              {last.effects.map((e, i) => (
                <Item key={i} name={e.name} detail={e.off ? "Off" : undefined} />
              ))}
            </Items>
            <Why>Ask the chat to change these.</Why>
          </Fold>
        )}
        {animation.length > 0 && (
          <Fold id="animation" title="Animation" state={animation.length === 1 ? "1 move" : `${animation.length} moves`}>
            <Items label="Animation">
              {animation.map((a, i) => (
                <Item key={i} name={a.what} detail={clock(a.at, seq.fps)} />
              ))}
            </Items>
          </Fold>
        )}
        {(wordy || one) && !full && (
          <Fold id="transform" title="Transform" state={changed ? changed[0]!.toUpperCase() + changed.slice(1) : "Unchanged"}>
            {wordy && scaleRow}
            {rotationRow}
            {wordy && opacityRow}
            {wordy && blendRow}
            {reasons(...[wordy && noScale, one && noTurn, wordy && noOpacity].filter((why) => why && why !== noMove && (wordy || why !== noScale)))}
          </Fold>
        )}
        <Fold id="time" title="Time" state={seconds(bar.end - bar.start, seq.fps)}>
          <Times start={bar.start} end={bar.end} fps={seq.fps} disabled={!!blocked} onTrim={trim}>
            {begins && <Fact label="Starts on">{hangs(begins)}</Fact>}
            {ends && <Fact label="Ends on">{`${hangs(ends)}${early ? ", now before its start" : ""}`}</Fact>}
          </Times>
        </Fold>
      </Held>
    </>
  );
}
