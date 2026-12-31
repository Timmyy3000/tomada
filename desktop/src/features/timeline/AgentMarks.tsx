import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { Bot, ChevronLeft, ChevronRight, Crosshair, Pencil, X } from "lucide-react";
import { HISTORY_KEYS, keyLabel } from "../../platform";
import { toggleHistory } from "../../app/layout/commands";
import { isVisible } from "../../app/layout/model";
import { useLayout } from "../../app/layout/store";
import { IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { groupKey, merged } from "../../domain/agentWork";
import type { LayerBar } from "../../domain/layers";
import { formatCompact } from "../../domain/time";
import type { Frames } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { closeAgentWork, INK_MS, shortName, showAgain, useAgentWork, type Lit, type PlacedTrace, type Step } from "./agentWork";
import { RULER_HEIGHT, timeToX } from "./timelineMath";
import css from "./AgentMarks.module.css";

/** A name begins at the piece's left edge: this much of it (px) must be white for the name to be dark. */
const NAME = 120;

/**
 * What an agent just changed of a piece, white with a shimmer. It goes in the piece right before its name: over its
 * pictures, under its words. `over`: pictures or sound, which stay to be seen; only its edge and its name's row are white.
 */
export function PieceLit({ lit, over = false, width, ppf, wave }: { lit: Lit; over?: boolean; width: number; ppf: number; wave?: ReactNode }) {
  // Another change to it begins anew.
  return <Light key={`${lit.n}:${lit.at}`} lit={lit} over={over} width={width} ppf={ppf} wave={wave} />;
}

function Light({ lit, over, width, ppf, wave }: { lit: Lit; over: boolean; width: number; ppf: number; wave: ReactNode }) {
  // Scrolled into view later, it goes on from where it is.
  const [since] = useState(() => Date.now() - lit.at);
  const [early, setEarly] = useState(since < INK_MS);
  useEffect(() => {
    if (!early) return undefined;
    const t = setTimeout(() => setEarly(false), INK_MS - since);
    return () => clearTimeout(t);
  }, [early, since]);
  const time = { "--since": `${-since}ms` } as CSSProperties;
  if (lit.keys) return lit.keys.map((at) => <span key={at} className={css.key} style={{ ...time, left: timeToX(at, ppf) }} data-agent-lit="key" aria-hidden />);
  const parts = (lit.parts ?? [[0, Infinity]]).map(([a, b]) => {
    const right = Math.min(width, timeToX(b, ppf));
    const left = Math.max(0, Math.min(timeToX(a, ppf), right - 2));
    return { left, width: Math.max(2, right - left) };
  });
  return parts.map((p) => (
    <span
      key={p.left}
      className={css.lit}
      style={{ ...time, ...p }}
      data-agent-lit={lit.level ? "level" : over ? "over" : "all"}
      data-calm={lit.calm || undefined}
      data-wave={!!wave || undefined}
      data-ink={(early && !lit.level && p.left === 0 && p.width >= Math.min(width, NAME)) || undefined}
      data-whole={!lit.parts || undefined}
      aria-hidden
    >
      {wave && (
        <span className={css.wave} style={{ left: -p.left }}>
          {wave}
        </span>
      )}
    </span>
  ));
}

/** The same for a bar of layers, which can hold many of which only some changed. */
export function BarLit({ bar, width, ppf }: { bar: LayerBar; width: number; ppf: number }) {
  // One number says whether any of its marks came or went, so a bar draws again only for its own. Mostly there are none.
  const which = useAgentWork(({ marks }) => (marks.size ? bar.layers.reduce((sum, l) => sum + (marks.get(l.id)?.n ?? 0), bar.group === undefined ? 0 : (marks.get(groupKey(bar.group))?.n ?? 0)) : 0));
  return which ? <BarLights bar={bar} width={width} ppf={ppf} which={which} /> : null;
}

function BarLights({ bar, width, ppf, which }: { bar: LayerBar; width: number; ppf: number; which: number }) {
  const lits = useMemo(() => {
    const steps = new Map<number, Lit & { keys: Frames[]; parts: [Frames, Frames][] }>();
    const { marks } = useAgentWork.getState();
    const of = (m: Lit) => {
      const step = steps.get(m.n) ?? { at: m.at, n: m.n, calm: m.calm, keys: [], parts: [] };
      steps.set(m.n, step);
      return step;
    };
    for (const l of bar.layers) {
      const m = marks.get(l.id);
      const at = l.start - bar.start;
      if (m?.keys) of(m).keys.push(...m.keys.map((k) => k + at));
      else if (m) of(m).parts.push(...(m.parts ?? [[0, l.end - l.start]]).map(([a, b]): [Frames, Frames] => [a + at, b + at]));
    }
    // A group's own are times of the film.
    const own = bar.group === undefined ? undefined : marks.get(groupKey(bar.group));
    if (own?.keys) of(own).keys.push(...own.keys.map((k) => k - bar.start));
    if (own?.parts) of(own).parts.push(...own.parts.map(([a, b]): [Frames, Frames] => [Math.max(0, a - bar.start), b - bar.start]));
    return [...steps.values()].flatMap(({ keys, parts, ...step }): Lit[] => {
      const spans = merged(parts);
      const all = spans.length === 1 && spans[0]![0] <= 0 && spans[0]![1] >= bar.end - bar.start;
      return [...(spans.length ? [all ? step : { ...step, parts: spans }] : []), ...(keys.length ? [{ ...step, keys: [...new Set(keys)] }] : [])];
    });
  }, [which, bar]); // eslint-disable-line react-hooks/exhaustive-deps
  return lits.map((lit) => <PieceLit key={`${lit.n}${lit.keys ? "k" : ""}`} lit={lit} width={width} ppf={ppf} />);
}

/** Where something was, or was cut, on the rows of the timeline. */
export const AgentTraces = memo(function AgentTraces({ heads, ppf }: { heads: number; ppf: number }) {
  const traces = useAgentWork((s) => s.traces);
  const stretches = useAgentWork((s) => s.stretches);
  return (
    <>
      {traces.map((t) => (
        <Trace key={t.key} of={t} heads={heads} left={heads + timeToX(t.start, ppf)} width={timeToX(t.end - t.start, ppf) - 2} />
      ))}
      {stretches.map((s) => (
        <span key={s.top} className={css.stretch} style={{ left: heads + timeToX(s.start, ppf), top: s.top, width: Math.max(2, timeToX(s.end - s.start, ppf) - 2), height: s.height }} data-agent-lit="stretch" aria-hidden />
      ))}
    </>
  );
});

function Trace({ of: t, heads, left, width }: { of: PlacedTrace; heads: number; left: number; width: number }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [gone, setGone] = useState(false);
  // Its row can have gone with it, and others be where it was: it isn't drawn over those. What changed with it may be.
  useLayoutEffect(() => {
    const content = ref.current?.parentElement;
    if (!content) return;
    const row = [...content.querySelectorAll<HTMLElement>("[data-track-id], [data-layer-row], [data-captions]")].find((r) => parseFloat(r.style.top) === t.top && parseFloat(r.style.height) === t.height);
    const others = [...(row?.querySelectorAll<HTMLElement>("[data-clip-id], [data-layers], [data-cue]") ?? [])].filter((el) => !el.querySelector("[data-agent-lit]") && !(el.dataset.clipId ?? el.dataset.layers ?? el.dataset.cue!).split(" ").includes(t.of));
    const from = left - heads;
    const covered = (el: HTMLElement) => parseFloat(el.style.left) < from + width - 2 && parseFloat(el.style.left) + parseFloat(el.style.width) > from + 2;
    setGone(!row || (!t.cut && others.some(covered)));
  }, [t]); // eslint-disable-line react-hooks/exhaustive-deps
  if (gone) return null;
  return t.cut ? (
    <span ref={ref} className={css.cut} style={{ left: left - 3.5, top: t.top - 3, height: t.height + 6 }} data-agent-trace="cut" aria-hidden />
  ) : (
    <span ref={ref} className={css.trace} style={{ left, top: t.top, width: Math.max(2, width), height: t.height }} data-agent-trace="was" aria-hidden>
      {t.name && width > 24 && <span>{t.name}</span>}
    </span>
  );
}

type By = string | null | undefined;

function Maker({ by, size }: { by: By; size: number }) {
  const Mark = by ? Bot : Pencil;
  return <Mark size={size} aria-hidden />;
}
/** Nobody is named who isn't known to have made it. */
const lead = (by: By) => (by ? shortName(by) : by === null ? "Several changes:" : "Changed elsewhere:");

const ago = (ms: number) => {
  const min = Math.floor(ms / 60_000);
  return min < 1 ? "just now" : min < 60 ? `${min} min ago` : `${Math.floor(min / 60)} h ago`;
};
const sentence = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
const OPEN_MS = 150;
const CLOSE_MS = 250;

/** One line in the timeline's header: who did what, where. Pointed at, the last steps. */
export function AgentLine({ fps }: { fps: number }) {
  const { by, steps, count, last, quiet, following } = useAgentWork();
  const step = steps[0];
  if (!step) return null;
  return <Line fps={fps} by={by} steps={steps} step={step} count={count} last={last} quiet={quiet} following={following} />;
}

function Line({ fps, by, steps, step, count, last, quiet, following }: { fps: number; by: By; steps: readonly Step[]; step: Step; count: number; last: number; quiet: boolean; following: boolean }) {
  const api = useEditorApi();
  const hasHistory = useEditor((s) => s.client.historyPage !== undefined);
  /** Pointed at it goes away by itself; pressed it stays. */
  const [open, setOpen] = useState<false | "pointed" | "pressed">(false);
  const [, tick] = useState(0);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  useEffect(() => {
    if (!quiet) return undefined;
    const t = setInterval(() => tick((x) => x + 1), 30_000);
    return () => clearInterval(t);
  }, [quiet]);
  const stop = () => {
    clearTimeout(timer.current);
    timer.current = undefined;
  };
  const soon = (to: boolean, ms: number) => {
    stop();
    timer.current = setTimeout(() => ((timer.current = undefined), setOpen((o) => (o === "pressed" ? o : to && "pointed"))), ms);
  };
  const goTo = (s: Step) => {
    setOpen(false);
    // Not on this timeline at all: into the scene, or back to the film.
    if (s.scene !== undefined && !s.ids.length) return void api.getState().openScene(s.scene);
    showAgain(s.ids, s.span);
    if (!s.span) return;
    if (api.getState().playTarget === "source") api.getState().backToTimeline();
    api.getState().seek(s.span[0]);
  };
  const says = quiet && count > 1 ? (by ? `made ${count} changes` : `${count} in all`) : step.says;
  const when = quiet ? `${count > 1 && Date.now() - last >= 60_000 ? "last one " : ""}${ago(Date.now() - last)}` : step.span ? formatCompact(step.span[0], fps) : "";
  return (
    <div className={css.line} data-agent-line={quiet ? "quiet" : "at work"}>
      {/* React counts the list as inside this, wherever it is drawn: going from the line to it isn't leaving. */}
      <div
        className={css.says}
        onPointerEnter={() => open && stop()}
        // Only a pointer that moves: the words change with each step, and can come to lie under one that rests.
        onPointerMove={(e) => !open && !timer.current && e.pointerType !== "touch" && (e.movementX || e.movementY) && soon(true, OPEN_MS)}
        onPointerLeave={() => soon(false, CLOSE_MS)}
      >
        <Popover
          open={!!open}
          passive={open === "pointed"}
          onClose={() => setOpen(false)}
          label="Last steps"
          placement="below"
          offset={-10}
          trigger={
            <button type="button" className={css.what} data-popover-trigger aria-haspopup="dialog" aria-expanded={!!open} title={open ? undefined : `${lead(by)} ${says}`} onClick={() => (stop(), setOpen((o) => (o === "pressed" ? false : "pressed")))}>
              <span className={css.maker}>
                <Maker by={by} size={15} />
              </span>
              <span key={quiet ? "sum" : step.n} className={css.words}>
                <b>{lead(by)}</b> {says}
              </span>
              {when && <span className={css.when}>{when}</span>}
            </button>
          }
        >
          <div className={css.steps}>
            {steps.map((s) => (
              <button key={s.n} type="button" className={css.step} onClick={() => goTo(s)}>
                <span>{sentence(s.says)}</span>
                {s.span && <span className={css.at}>{formatCompact(s.span[0], fps)}</span>}
              </button>
            ))}
            {hasHistory && (
              <>
                <div className={css.rule} />
                <button
                  type="button"
                  className={css.step}
                  onClick={() => {
                    setOpen(false);
                    if (!isVisible(useLayout.getState().layout, "history")) toggleHistory();
                  }}
                >
                  <span>All steps in History</span>
                  <span className={css.at}>{keyLabel(HISTORY_KEYS)}</span>
                </button>
              </>
            )}
          </div>
        </Popover>
      </div>
      {quiet ? (
        <>
          <button type="button" className={css.follow} data-show onClick={() => showAgain([...useAgentWork.getState().touched.keys()])}>
            {count > 1 ? "Show them" : "Show it"}
          </button>
          <IconButton label="Close" title="Close" className={css.close} onClick={closeAgentWork}>
            <X size={14} />
          </IconButton>
        </>
      ) : (
        <button
          type="button"
          className={css.follow}
          aria-pressed={following}
          title="The timeline goes where the agent works"
          onClick={() => {
            const away = !following && step.scene !== undefined;
            useAgentWork.setState({ following: !following, ...(following || away ? {} : { going: { ids: new Set(step.ids), span: step.span } }) });
            if (away) void api.getState().openScene(step.scene!);
          }}
        >
          <Crosshair size={14} aria-hidden />
          <span>Follow</span>
        </button>
      )}
    </div>
  );
}

/** While the agent works out of view: a tab at that edge of the timeline, which goes there. */
export function EdgeTab({ scroller, heads, ppf, fps }: { scroller: RefObject<HTMLElement | null>; heads: number; ppf: number; fps: number }) {
  const step = useAgentWork((s) => (s.quiet ? undefined : s.steps[0]));
  const by = useAgentWork((s) => s.by);
  const [side, setSide] = useState<"left" | "right" | null>(null);
  const span = step?.span;
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !span) return setSide(null);
    const look = () => {
      const [from, to] = [el.scrollLeft, el.scrollLeft + el.clientWidth - heads];
      setSide(!el.clientWidth ? null : timeToX(span[1], ppf) <= from ? "left" : timeToX(span[0], ppf) >= to ? "right" : null);
    };
    look();
    el.addEventListener("scroll", look, { passive: true });
    return () => el.removeEventListener("scroll", look);
  }, [scroller, span, heads, ppf]);
  if (!side || !step || !span) return null;
  const at = formatCompact(span[0], fps);
  return (
    <button type="button" className={css.edge} style={{ top: 42 + RULER_HEIGHT + 2, ...(side === "left" ? { left: heads + 4 } : { right: 14 }) }} data-side={side} aria-label={by ? `Go to where ${shortName(by)} works, ${at}` : `Go to the newest change, ${at}`} onClick={() => showAgain(step.ids, span)}>
      {side === "left" && <ChevronLeft size={14} strokeWidth={2.2} aria-hidden />}
      {by ? <b>{shortName(by)}</b> : <Pencil size={12} aria-hidden />}
      <span>{at}</span>
      {side === "right" && <ChevronRight size={14} strokeWidth={2.2} aria-hidden />}
    </button>
  );
}
