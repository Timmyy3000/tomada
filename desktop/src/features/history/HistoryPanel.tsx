import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { Bot, ChevronRight, X } from "lucide-react";
import { HISTORY_LIST_ID, toggleHistory } from "../../app/layout/commands";
import { useHeaderSlots } from "../../app/layout/headerSlots";
import { isVisible } from "../../app/layout/model";
import { useLayout } from "../../app/layout/store";
import { Button, IconButton } from "../../components/Button";
import { OverlayScroll } from "../../components/OverlayScroll";
import { difference, inFilm, inWords, linesOf, requestsOf, rowName, whoName, whoOf, type HistoryRow, type Who } from "../../domain/history";
import { useEditor, useEditorApi } from "../../state/store";
import { relativeDay } from "../home/homeLogic";
import { ClaudeMark, CodexMark } from "../settings/providerMarks";
import { useSteps } from "./useSteps";
import styles from "./HistoryPanel.module.css";

/** One row of the list: a line, or one of the steps of a line that is open. */
interface Item {
  key: string;
  name: string;
  /** Its steps, the newest first: going there is going to the first. */
  steps: HistoryRow[];
  child: boolean;
}

/** How near its end (px) the list asks for older steps. */
const NEAR = 400;

/**
 * Everything done to the film, the newest first, whoever did it. Under the "Now" line is what is in the film; what was
 * undone stays in its place, dimmed. Going to a step is one new step, so nothing is lost and one Undo takes it back.
 */
export function HistoryPanel() {
  const api = useEditorApi();
  const shown = useLayout((l) => isVisible(l.layout, "history"));
  const slot = useHeaderSlots((s) => s.slots.history);
  const { rows, more, failed, again } = useSteps(shown);
  // The chats change with every word an agent writes; what matters here only with each edit it makes.
  const landed = useEditor((s) => s.chats.flatMap((c) => c.messages.flatMap((m) => (m.activity?.landed ? [`${m.id}:${m.activity.landed.length}`] : []))).join());
  const lines = useMemo(() => linesOf(rows ?? [], requestsOf(api.getState().chats)), [api, rows, landed]);
  const known = useMemo(() => new Map((rows ?? []).map((r) => [r.id, r])), [rows]);
  const head = rows?.[0]?.id ?? 0;
  const film = useMemo(() => inFilm(known, head).edits, [known, head]);
  /** The newest edit that is in the film: it is as it was right after that one. */
  const top = film.size ? Math.max(...film) : 0;

  const [open, setOpen] = useState<readonly string[]>([]);
  const [over, setOver] = useState<string | null>(null);
  const [active, setActive] = useState<string | null>(null);
  const [keyboard, setKeyboard] = useState(false);
  const list = useRef<HTMLElement>(null);

  const items = useMemo(
    () =>
      lines.flatMap((l): Item[] => [
        { key: l.key, name: l.name, steps: l.rows, child: false },
        ...(open.includes(l.key) && l.rows.length > 1 ? l.rows.map((r): Item => ({ key: `${l.key}/${r.id}`, name: rowName(r), steps: [r], child: true })) : []),
      ]),
    [lines, open],
  );
  const at = Math.max(0, items.findIndex((i) => i.key === active));
  const current = items[at];
  const pointed = items.find((i) => i.key === over) ?? (keyboard ? current : undefined);
  const isHere = (i: Item) => i.steps[0]!.id === top;
  const change = useMemo(() => (pointed && pointed.steps[0]!.id !== top ? difference(known, head, pointed.steps[0]!.id) : undefined), [pointed, known, head, top]);
  const [out, back] = useMemo(() => [new Set(change?.out.map((r) => r.id)), new Set(change?.back.map((r) => r.id))], [change]);

  // A short list, or one of few long lines, doesn't scroll: it asks by itself until it does.
  const ask = () => {
    const el = list.current;
    if (more && el && el.scrollHeight - el.scrollTop - el.clientHeight < NEAR) more();
  };
  useEffect(() => {
    if (shown) ask();
  });
  useLayoutEffect(() => {
    if (keyboard && current) document.getElementById(idOf(current.key))?.scrollIntoView?.({ block: "nearest" });
  }, [keyboard, current?.key]); // eslint-disable-line react-hooks/exhaustive-deps

  const goTo = (item: Item) => {
    const step = item.steps[0]!;
    if (step.id === top) return;
    const s = api.getState();
    // The one Redo would make again is just that; anything else is a step of its own.
    const undone = (rows ?? []).filter((r) => r.kind === "edit" && r.id > top && r.id <= step.id);
    void (undone.length === 1 && s.canRedo ? s.redo() : s.goTo(step.id, step.kind === "create" ? "the start" : `“${item.name}”`));
    setActive(null);
    setOver(null);
    if (list.current) list.current.scrollTop = 0;
  };
  const flip = (key: string) => setOpen((o) => (o.includes(key) ? o.filter((k) => k !== key) : [...o, key]));
  const latest = useRef({ goTo, flip });
  latest.current = { goTo, flip };
  /** The same for as long as the panel lives, so a row draws again only for what it shows. */
  const act = useMemo(
    () => ({
      go: (i: Item) => latest.current.goTo(i),
      press: (i: Item) => {
        setActive(i.key);
        if (i.steps.length > 1) latest.current.flip(i.key);
      },
      point: setOver,
    }),
    [],
  );

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.ctrlKey || e.altKey || e.metaKey || !current) return;
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: items.length - 1 }[e.key];
    const isOpen = open.includes(current.key);
    // The first key only shows where it is: nothing is done to a step that wasn't marked.
    if (!keyboard && ["ArrowDown", "ArrowUp", "Enter"].includes(e.key)) {
      setActive(current.key);
      setKeyboard(true);
      setOver(null);
      e.preventDefault();
      return;
    }
    if (to !== undefined) setActive(items[Math.min(Math.max(to, 0), items.length - 1)]!.key);
    else if (e.key === "Enter") goTo(current);
    else if (e.key === "ArrowRight") {
      if (current.steps.length > 1 && !isOpen) flip(current.key);
    } else if (e.key === "ArrowLeft") {
      if (isOpen) flip(current.key);
      else if (current.child) setActive(current.key.split("/")[0]!);
    } else return;
    setKeyboard(true);
    setOver(null);
    e.preventDefault();
  };

  const close = slot && createPortal(
    <IconButton label="Close History" onClick={toggleHistory}>
      <X size={17} />
    </IconButton>,
    slot,
  );
  const nothing = !!rows && !lines.some((l) => l.rows[0]!.kind === "edit") && !more;
  const [says, about] = change === undefined ? ["Nothing is ever deleted", "Going back is one step, and one Undo takes it back."] : inWords(change);
  /** The first line with something of the film in it: "Now" is above it. */
  const now = items.find((i) => !i.child && (i.steps[0]!.kind === "create" || i.steps.some((r) => film.has(r.id))))?.key;
  let day = "Today";
  return (
    <div className={styles.panel}>
      {close}
      {failed && (
        <div className={styles.empty} role="alert">
          <b>The history couldn’t be read</b>
          Your film is as it was.
          <Button onClick={again}>Try again</Button>
        </div>
      )}
      {nothing && (
        <div className={styles.empty}>
          <b>No edits yet</b>
          Every edit you or an agent makes is listed here. You can go back to any of them.
        </div>
      )}
      <OverlayScroll
        id={HISTORY_LIST_ID}
        role="tree"
        aria-label="Steps, the newest first"
        aria-activedescendant={current && idOf(current.key)}
        tabIndex={nothing ? -1 : 0}
        hidden={nothing}
        viewportRef={list}
        wrapperClassName={styles.scroll}
        className={styles.list}
        onScroll={ask}
        onKeyDown={onKeyDown}
        onFocus={() => setKeyboard(document.documentElement.dataset.input === "keyboard")}
        onBlur={() => setKeyboard(false)}
        onPointerLeave={() => setOver(null)}
      >
        {items.map((i) => {
          const { at: when } = i.steps[0]!;
          const its = when === undefined ? "Earlier" : relativeDay(when);
          const heading = !i.child && its !== day ? (day = its) : null;
          const inside = i.steps.filter((r) => film.has(r.id)).length;
          return (
            <Row
              key={i.key}
              item={i}
              now={i.key === now}
              day={heading}
              open={i.steps.length > 1 ? open.includes(i.key) : undefined}
              held={i.steps[0]!.kind === "create" ? 1 : inside}
              here={isHere(i)}
              undoneLast={i.steps[0]!.id > top}
              active={keyboard && i === current}
              change={i.steps.some((r) => out.has(r.id)) ? "out" : i.steps.some((r) => back.has(r.id)) ? "back" : undefined}
              act={act}
            />
          );
        })}
      </OverlayScroll>
      {rows && !nothing && (
        <div className={styles.foot} aria-live="polite">
          <b>{says}</b>
          {about}
        </div>
      )}
    </div>
  );
}

const idOf = (key: string) => `history-${key}`;

const MARK: Record<Exclude<Who, "you">, typeof ClaudeMark> = { claude: ClaudeMark, codex: CodexMark, agent: ({ size = 14 }) => <Bot size={size} aria-hidden /> };

const Row = memo(function Row({
  item,
  now,
  day,
  open,
  held,
  here,
  undoneLast,
  active,
  change,
  act,
}: {
  item: Item;
  /** The "Now" line is above it. */
  now: boolean;
  /** The day that begins with it. */
  day: string | null;
  open: boolean | undefined;
  /** How many of its steps are in the film. */
  held: number;
  /** The film is as it was right after it. */
  here: boolean;
  /** Undone, with nothing done since. */
  undoneLast: boolean;
  active: boolean;
  /** What going where is pointed at would do to it. */
  change: "out" | "back" | undefined;
  act: { go: (i: Item) => void; press: (i: Item) => void; point: (key: string) => void };
}) {
  const step = item.steps[0]!;
  const n = item.steps.length;
  const who = whoOf(step.author);
  const Mark = who === "you" || step.kind === "create" ? null : MARK[who];
  const time = step.at === undefined ? "" : new Date(step.at).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  const count = n > 1 ? `${held > 0 && held < n ? `${held} of ` : ""}${n} edits` : "";
  const said = [item.name, count, step.kind === "create" ? "" : whoName(step), time, held === 0 ? "undone" : here ? "the film is here" : ""].filter(Boolean).join(", ");
  return (
    <>
      {now && (
        <div className={styles.now} role="presentation">
          Now
        </div>
      )}
      {day && (
        <div className={styles.day} role="presentation">
          {day}
        </div>
      )}
      <div
        id={idOf(item.key)}
        className={styles.row}
        role="treeitem"
        aria-level={item.child ? 2 : 1}
        aria-expanded={open}
        aria-selected={active}
        aria-label={said}
        title={[item.name, step.kind === "create" ? "" : whoName(step), step.at === undefined ? "" : new Date(step.at).toLocaleString()].filter(Boolean).join("\n")}
        data-child={item.child || undefined}
        data-out={held === 0 || undefined}
        data-here={here || undefined}
        data-active={active || undefined}
        data-change={change}
        onPointerEnter={() => act.point(item.key)}
        onClick={() => act.press(item)}
      >
        {!item.child && <span className={styles.mark}>{Mark && <Mark size={14} />}</span>}
        <span className={styles.name}>{item.name}</span>
        {n > 1 && (
          <>
            <span className={styles.count}>{count}</span>
            <ChevronRight size={14} className={styles.arrow} aria-hidden />
          </>
        )}
        <span className={styles.when}>{held === 0 ? "Undone" : time}</span>
        {!here && (
          <button
            type="button"
            tabIndex={-1}
            className={styles.go}
            onClick={(e) => {
              e.stopPropagation();
              act.go(item);
            }}
          >
            {undoneLast ? "Bring back" : "Go back here"}
          </button>
        )}
      </div>
    </>
  );
});
