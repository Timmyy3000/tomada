import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { ArrowLeft, Check, ChevronDown, ChevronRight, Copy, MessageSquare, MoveUpRight, Pencil, Settings, Square, SquarePen, Trash2, Undo2, type LucideIcon } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Switch } from "../../components/Switch";
import { usePanelSlot } from "../../app/layout/panels";
import { isEditable } from "../../app/spaceKey";
import { clock, fixedSince, listed, pastReviews, SHOT_SAYS, type Place, type ReviewNote, type ShapeKind } from "../../domain/review";
import { sequenceDuration } from "../../domain/edits";
import type { Project } from "../../domain/types";
import { ariaKeys, isMac, keyLabel } from "../../platform";
import { useEditor, useEditorApi } from "../../state/store";
import { Gear, useGearLabel } from "../settings/Gear";
import { COLORS, pathOf, thick } from "./pictures";
import { FIELD_ID } from "./ReviewViewer";
import { copyAgain, discard, edit, editShot, enterReview, finish, leaveReview, placesOf, remove, reopen, save, select, selectNext, sync, tick, undoLine, unremove, useReview, write } from "./store";
import styles from "./Review.module.css";

/** At the top in the middle, in both: where one came in is where one goes out. It stands in the bar's empty stretch, and is as wide as that lets it. */
export function ReviewSwitch() {
  const api = useEditorApi();
  const on = useReview((s) => s.on);
  const can = useEditor((s) => s.client.reviewLook !== undefined);
  const side = (label: string, Icon: LucideIcon, here: boolean, key: string, says: string, go: () => void) => (
    <button type="button" aria-label={label} aria-pressed={here} {...(here ? {} : { "aria-keyshortcuts": key, title: `${says}  ${key === "Escape" ? "Esc" : key}` })} onClick={go}>
      <Icon size={16} aria-hidden />
      <span>{label}</span>
      {!here && <kbd>{key === "Escape" ? "Esc" : key}</kbd>}
    </button>
  );
  return (
    <div className={styles.middle} data-tauri-drag-region>
      {can && (
        <div className={styles.modes} role="group" aria-label="Edit or review">
          {side("Edit", SquarePen, !on, "Escape", "Back to editing, at this picture", leaveReview)}
          {side("Review", MessageSquare, on, "R", "Watch the film, and draw and write on it", () => void enterReview(api))}
        </div>
      )}
    </div>
  );
}

const TOOLS = [
  { id: "pen", label: "Pen", Icon: Pencil, title: "Pen" },
  { id: "arrow", label: "Arrow", Icon: MoveUpRight, title: "Arrow  Shift+drag" },
  { id: "box", label: "Box", Icon: Square, title: `Box  ${keyLabel("Ctrl+drag")}` },
] as const satisfies { id: ShapeKind; label: string; Icon: unknown; title: string }[];

export function ReviewRail() {
  const api = useEditorApi();
  const tool = useReview((s) => s.tool);
  const color = useReview((s) => s.color);
  const drawn = useReview((s) => !!s.draft?.shapes.length);
  const gear = useGearLabel();
  return (
    <div className={styles.rail}>
      {TOOLS.map(({ id, label, Icon, title }) => (
        <IconButton key={id} label={label} title={title} className={styles.tool} aria-pressed={tool === id} onClick={() => useReview.setState({ tool: id })}>
          <Icon size={18} aria-hidden />
        </IconButton>
      ))}
      <hr />
      {(["red", "yellow"] as const).map((c) => (
        <IconButton key={c} label={c === "red" ? "Red" : "Yellow"} className={styles.tool} aria-pressed={color === c} onClick={() => useReview.setState({ color: c })}>
          <span className={styles.dot} style={{ background: COLORS[c] }} />
        </IconButton>
      ))}
      <hr />
      <IconButton label="Take back the last line" title={`Take back the last line  ${keyLabel("Ctrl+Z")}`} aria-keyshortcuts={ariaKeys("Ctrl+Z")} className={styles.tool} disabled={!drawn} onClick={() => (useReview.setState((s) => ({ draft: s.draft && { ...s.draft, drewLast: true } })), undoLine())}>
        <Undo2 size={18} aria-hidden />
      </IconButton>
      <span className={styles.space} />
      <IconButton label={gear} title={`${gear}  ${keyLabel("Ctrl+,")}`} className={styles.tool} aria-keyshortcuts={ariaKeys("Ctrl+,")} onClick={() => api.getState().openSettings()}>
        <Gear>
          <Settings size={18} strokeWidth={1.7} aria-hidden />
        </Gear>
      </IconButton>
    </div>
  );
}

const field = () => document.getElementById(FIELD_ID) as HTMLTextAreaElement | null;

/**
 * Keys in Review. A letter starts a note, so none of them is a shortcut here: it goes into the field, and nothing else
 * hears of it. R, outside of Review, goes in.
 */
export function ReviewKeys() {
  const api = useEditorApi();
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const { on, tab, draft, selected } = useReview.getState();
      const s = api.getState();
      if (e.isComposing || s.screen !== "editor" || !s.project || document.querySelector('[aria-modal="true"]')) return;
      const mod = e.ctrlKey || e.metaKey;
      const inField = e.target === field();
      const typing = isEditable(e.target);
      if (!on) {
        if (!typing && !mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "r" && s.client.reviewLook) {
          e.preventDefault();
          void enterReview(api);
        }
        return;
      }
      const done = () => {
        e.preventDefault();
        e.stopPropagation();
      };
      if (typing && !inField) return;
      if (e.key === "Escape" && !e.defaultPrevented) {
        if (e.target instanceof Element && e.target.closest('[role="menu"], [role="dialog"]')) return;
        done();
        return draft ? discard(api) : leaveReview();
      }
      if (mod && e.key === "Enter" && selected && !draft) {
        done();
        return editShot(api, selected);
      }
      // The film's own undo belongs to editing. In the field what was typed goes back as anywhere, once no line is newer.
      if (mod && ["z", "y"].includes(e.key.toLowerCase())) {
        if ((!e.shiftKey && e.key.toLowerCase() === "z" && undoLine()) || !inField) done();
        else e.stopPropagation();
        return;
      }
      if (mod || e.altKey || tab === "chat") return;
      const empty = !draft?.text && (!inField || !field()!.value);
      if (empty && (e.key === "ArrowLeft" || e.key === "ArrowRight") && !(e.target instanceof Element && e.target.closest('[role="tablist"]'))) {
        done();
        if (!draft) s.step(e.key === "ArrowLeft" ? -1 : 1);
      } else if (empty && !draft && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
        done();
        selectNext(api, e.key === "ArrowUp" ? -1 : 1);
      } else if (inField && empty && !draft && e.key === " ") {
        done();
        if (!e.repeat) s.togglePlay();
      } else if (!inField && e.key.length === 1 && e.key !== " ") {
        e.stopPropagation();
        // The letter itself then goes where the focus is: into the field.
        field()?.focus();
      }
    };
    // Before anything else hears of them.
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [api]);
  return null;
}

/** "3 January", and the year when it isn't this one. */
function dayOf(iso: string): string {
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return "This review";
  return at.toLocaleDateString("en-GB", { day: "numeric", month: "long", ...(at.getFullYear() === new Date().getFullYear() ? {} : { year: "numeric" }) });
}

function Still({ note, project }: { note: ReviewNote; project: Project }) {
  const api = useEditorApi();
  const { width, height } = project.sequence.frame;
  const path = note.still_drawn ?? note.still;
  const url = path ? api.getState().client.reviewPictureUrl?.(project.id, path) : undefined;
  return (
    <span className={styles.still} style={{ width: 54 * Math.min(1.6, Math.max(0.72, width / height)) }}>
      {url ? (
        <img src={url} alt="" loading="lazy" />
      ) : (
        <svg viewBox={`0 0 ${width} ${height}`} className={styles.lines} aria-hidden>
          {note.shapes.map((s, i) => (
            <path key={i} d={pathOf(s, width, height)} stroke={COLORS[s.color]} strokeWidth={thick(width, height) * 2} />
          ))}
        </svg>
      )}
    </span>
  );
}

function Row({ note: n, place, project, past }: { note: ReviewNote; place: Place | undefined; project: Project; past?: boolean }) {
  const api = useEditorApi();
  const on = useReview((s) => s.selected === n.id);
  const writing = useReview((s) => s.draft !== null);
  const fps = project.sequence.fps;
  const lost = place?.state === "gone" || place?.state === "unclear";
  // While the film passes it. Only this row hears of it, and only when it begins and ends.
  const passing = useEditor((s) => s.playing && !past && !!place && !lost && s.frame >= place.frame && s.frame < (place.end ?? place.frame + 1.5 * fps));
  const row = useRef<HTMLLIElement>(null);
  useEffect(() => {
    if (on || passing) row.current?.scrollIntoView?.({ block: "nearest" });
  }, [on, passing]);
  const done = n.state !== "open";
  const when = clock(place?.frame ?? n.film_frame, fps);
  const says = place && SHOT_SAYS[place.state];
  const last = n.settled.at(-1);
  return (
    <li ref={row} className={styles.note} data-on={on || undefined} data-passing={passing || undefined} data-done={(done && !past) || undefined} data-past={past || undefined}>
      <button type="button" className={styles.show} aria-label={`Show the note at ${when}`} aria-pressed={on} onClick={() => select(api, n.id)} onDoubleClick={() => !past && !done && edit(api, n.id)} />
      {past ? (
        <span className={styles.tick} data-done>
          <Check size={12} strokeWidth={3} aria-hidden />
        </span>
      ) : (
        <button type="button" className={styles.tick} role="checkbox" aria-checked={done} aria-label={`Done: ${n.text || "a drawing"}`} data-done={done || undefined} onClick={() => tick(api, n.id)}>
          {done && <Check size={12} strokeWidth={3} aria-hidden />}
        </button>
      )}
      <Still note={n} project={project} />
      <span className={styles.body}>
        <span className={styles.meta}>
          <b>
            {lost ? `Was at ${when}` : when}
            {place?.end != null && ` – ${clock(place.end, fps)}`}
          </b>
          {n.clip && <i title={n.clip.name}>{n.clip.name.replace(/\.[^.]{1,5}$/, "")}</i>}
        </span>
        <span className={styles.words} data-none={!n.text || undefined}>
          {n.text || "Only a drawing"}
        </span>
        {n.comments.slice(-1).map((c) => (
          <span key={c.opening} className={styles.why}>{`Opened again: ${c.text}`}</span>
        ))}
        {past && last && <span className={styles.says}>{last.by === "person" ? "You ticked it off" : `Fixed: ${last.says ?? ""}`}</span>}
        {says && !past && (
          <span className={styles.why} data-lost={lost || undefined}>
            {says}
          </span>
        )}
        {on && !past && place?.clip && !writing && (
          <Button className={styles.editShot} aria-keyshortcuts={ariaKeys("Ctrl+Enter")} onClick={() => editShot(api, n.id)}>
            Edit this shot <span className={styles.key}>{keyLabel("Ctrl+Enter")}</span>
          </Button>
        )}
      </span>
      {past ? (
        <button type="button" className={`${styles.link} ${styles.again}`} disabled={writing} onClick={() => reopen(api, n.id)}>
          Reopen
        </button>
      ) : (
        on &&
        !writing && (
          <span className={styles.acts}>
            {!done && (
              <IconButton label="Change the note" onClick={() => edit(api, n.id)}>
                <Pencil size={15} />
              </IconButton>
            )}
            <IconButton label="Delete the note" onClick={() => remove(api, n.id)}>
              <Trash2 size={15} />
            </IconButton>
          </span>
        )
      )}
    </li>
  );
}

function Composer({ project }: { project: Project }) {
  const api = useEditorApi();
  const draft = useReview((s) => s.draft);
  const ready = useReview((s) => s.status === "ready");
  const keepPlaying = useReview((s) => s.keepPlaying);
  const playing = useEditor((s) => s.playing);
  const fps = project.sequence.fps;
  const now = useEditor((s) => (s.playing ? null : clock(s.frame, fps)));
  const box = useRef<HTMLTextAreaElement>(null);
  // What is changed or opened again is typed here, and the field is ready for it.
  const doing = draft ? draft.for + draft.id : null;
  useEffect(() => {
    if (!doing) return;
    box.current?.focus();
    box.current?.setSelectionRange(box.current.value.length, box.current.value.length);
  }, [doing]);
  const onKeyDown = (e: ReactKeyboardEvent) => {
    if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    save(api);
  };
  const clip = draft?.place?.clip?.name.replace(/\.[^.]{1,5}$/, "");
  const ask = draft?.for === "reopen" ? "What is still wrong?" : draft ? "Add a few words, or press Enter" : now === null ? "Type a note" : `Type a note at ${now}`;
  return (
    <div
      className={styles.composer}
      data-writing={draft ? "" : undefined}
      onMouseDown={(e) => {
        if (e.target !== e.currentTarget) return;
        e.preventDefault();
        box.current?.focus();
      }}
    >
      {draft && (
        <div className={styles.writing}>
          <b>{draft.for === "reopen" ? `Reopen ${clock(draft.frame, fps)}` : clock(draft.frame, fps)}</b>
          {clip && <i>{clip}</i>}
          <button type="button" className={styles.link} onClick={() => discard(api)}>
            {draft.for === "new" ? "Discard" : "Cancel"} <span className={styles.key}>Esc</span>
          </button>
        </div>
      )}
      <textarea ref={box} id={FIELD_ID} rows={1} className={styles.field} aria-label="Note" disabled={!ready} placeholder={ask} value={draft?.text ?? ""} onChange={(e) => write(api, e.target.value)} onKeyDown={onKeyDown} />
      <div className={styles.foot}>
        <span className={styles.keep} title="The film goes on while you draw or write. The note keeps the picture where you began.">
          <Switch label="Keep playing" checked={keepPlaying} onChange={(on) => useReview.setState({ keepPlaying: on })} />
          <span aria-hidden>Keep playing</span>
        </span>
        {draft && (
          <Button variant="primary" onClick={() => save(api)}>
            {draft.for === "reopen" ? "Reopen" : draft.resume && !playing ? "Save and play on" : "Save"} <span className={styles.key}>Enter</span>
          </Button>
        )}
      </div>
    </div>
  );
}

function PastReviews({ project }: { project: Project }) {
  const file = useReview((s) => s.file)!;
  const reviews = pastReviews(file);
  const [open, setOpen] = useState<ReadonlySet<number>>(() => new Set(reviews.slice(0, 1).map((r) => r.number)));
  const places = placesOf(file, project);
  return (
    <>
      <div className={styles.back}>
        <IconButton label="Back to the notes" onClick={() => useReview.setState({ past: false, selected: null })}>
          <ArrowLeft size={16} />
        </IconButton>
        Past reviews
      </div>
      <div className={styles.list}>
        {reviews.map((r) => {
          const on = open.has(r.number);
          const Arrow = on ? ChevronDown : ChevronRight;
          return (
            <div key={r.number}>
              <button type="button" className={styles.round} aria-expanded={on} onClick={() => setOpen(new Set(on ? [...open].filter((n) => n !== r.number) : [...open, r.number]))}>
                <Arrow size={15} aria-hidden />
                {dayOf(r.finished)}
                <i>{r.notes.length} settled</i>
              </button>
              {on && (
                <ul className={styles.list}>
                  {r.notes.map((n) => (
                    <Row key={n.id} note={n} place={places.get(n.id)} project={project} past />
                  ))}
                </ul>
              )}
            </div>
          );
        })}
      </div>
    </>
  );
}

function Empty() {
  const mod = isMac ? "Cmd" : "Ctrl";
  return (
    <div className={styles.empty}>
      <h2>Watch, and say what you see</h2>
      <p>Draw on the picture or just type. The film stops there, and goes on when you press Enter.</p>
      <dl>
        {[["Drag", "Pen"], ["Shift + drag", "Arrow"], [`${mod} + drag`, "Box"], ["Space", "Play and pause"], ["← →", "One frame back or on"]].map(([k, v]) => (
          <div key={k} style={{ display: "contents" }}>
            <dt>{k}</dt>
            <dd>{v}</dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

function Line({ bad, children }: { bad?: boolean; children: ReactNode }) {
  return (
    <div className={styles.line} data-bad={bad || undefined} role={bad ? "alert" : "status"}>
      {children}
    </div>
  );
}

function Notes({ project }: { project: Project }) {
  const api = useEditorApi();
  const { file, status, why, past, told, removed, hideDone, folder } = useReview();
  const total = sequenceDuration(project.sequence);
  if (status === "newer" || status === "unreadable")
    return (
      <div className={styles.empty}>
        <h2>{status === "newer" ? "These notes are from a newer Tomada" : "These notes can’t be read"}</h2>
        <p>{status === "newer" ? "Update Tomada to see them and add to them. Nothing was changed." : "The file is damaged, or it is something else. Nothing was changed."}</p>
        <p className="selectable">{folder}</p>
      </div>
    );
  if (!file) return <div className={styles.empty}>{why && <Line bad>The notes can’t be read: {why}</Line>}</div>;
  const places = placesOf(file, project);
  const all = listed(file);
  const open = all.filter((n) => n.state === "open").length;
  const done = all.length - open;
  const fixed = fixedSince(file).length;
  const reviews = pastReviews(file).length;
  // In the order of the film as it is now. What has no place any more stays between what it was between.
  const order = [...all].sort((a, b) => (places.get(a.id)?.frame ?? 0) - (places.get(b.id)?.frame ?? 0));
  return (
    <>
      {past ? (
        <PastReviews project={project} />
      ) : (
        <>
          {told && (
            <div className={styles.told} role="status">
              <b>
                <Check size={15} aria-hidden />
                Review finished
              </b>
              <p>
                {!told.open
                  ? "Nothing is open."
                  : told.copied
                    ? `${told.open === 1 ? "1 open note is" : `${told.open} open notes are`} copied. Paste ${told.open === 1 ? "it" : "them"} into any agent’s chat. What it fixes moves to Past reviews by itself.`
                    : `${told.open === 1 ? "1 note is" : `${told.open} notes are`} open. Copying didn’t work just now.`}
              </p>
              {told.open > 0 && (
                <Button onClick={() => void copyAgain(api)}>
                  <Copy size={13} aria-hidden />
                  {told.copied ? "Copy again" : "Copy for an agent"}
                </Button>
              )}
            </div>
          )}
          {!told && fixed > 0 && (
            <button type="button" className={styles.since} onClick={() => useReview.setState({ past: true, selected: null })}>
              <Check size={15} aria-hidden />
              <span>{fixed === 1 ? "1 note" : `${fixed} notes`} fixed since your last review</span>
              <ChevronRight size={15} aria-hidden />
            </button>
          )}
          {all.length ? (
            <>
              <div className={styles.sum}>
                <span>
                  {open} open{done > 0 && `, ${done} done`}
                </span>
                {done > 0 && (
                  <button type="button" className={styles.link} onClick={() => useReview.setState({ hideDone: !hideDone })}>
                    {hideDone ? "Show done" : "Hide done"}
                  </button>
                )}
              </div>
              <ul className={styles.list} aria-label="Notes">
                {order.filter((n) => !hideDone || n.state === "open").map((n) => (
                  <Row key={n.id} note={n} place={places.get(n.id)} project={project} />
                ))}
              </ul>
            </>
          ) : reviews || total === 0 ? (
            <div className={styles.empty}>
              <h2>{total === 0 ? "Nothing to watch yet" : "No open notes"}</h2>
              <p>{total === 0 ? "Put something on the timeline first." : "Draw on the picture or just type to add one."}</p>
            </div>
          ) : (
            <Empty />
          )}
          {reviews > 0 && (
            <button type="button" className={styles.pastRow} onClick={() => useReview.setState({ past: true, selected: null })}>
              <ChevronRight size={15} aria-hidden />
              Past reviews
              <i>{reviews === 1 ? "1 review" : `${reviews} reviews`}</i>
            </button>
          )}
        </>
      )}
      {why && (
        <Line bad>
          <span>Not saved yet: {why}</span>
          <Button onClick={() => void sync(api)}>Try again</Button>
        </Line>
      )}
      {removed && (
        <Line>
          Note deleted
          <Button onClick={() => unremove(api)}>Undo</Button>
        </Line>
      )}
    </>
  );
}

function Chat() {
  return <div className={styles.chat} role="tabpanel" aria-labelledby="review-chat" ref={usePanelSlot("agent", true)} />;
}

/** The notes, and the chat beside them, in the place of the docks. */
export function ReviewPanel({ project }: { project: Project }) {
  const api = useEditorApi();
  const tab = useReview((s) => s.tab);
  const can = useReview((s) => !!s.file?.notes.length && !s.told && s.status === "ready" && !s.past && listed(s.file).length > 0);
  return (
    <div className={styles.panel} data-chat={tab === "chat" || undefined}>
      <div className={styles.top}>
        <div role="tablist" aria-label="Notes and chat">
          {(["notes", "chat"] as const).map((t) => (
            <button
              key={t}
              type="button"
              role="tab"
              id={`review-${t}`}
              className={styles.tab}
              aria-selected={tab === t}
              tabIndex={tab === t ? 0 : -1}
              onClick={() => useReview.setState({ tab: t })}
              onKeyDown={(e) => {
                if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
                const to = t === "notes" ? "chat" : "notes";
                useReview.setState({ tab: to });
                document.getElementById(`review-${to}`)?.focus();
              }}
            >
              {t === "notes" ? "Notes" : "Chat"}
            </button>
          ))}
        </div>
        {can && tab === "notes" && (
          <Button title="Close this review, and copy what is open for an agent" onClick={() => void finish(api)}>
            <Check size={15} aria-hidden />
            Finish review
          </Button>
        )}
      </div>
      {tab === "chat" ? (
        <Chat />
      ) : (
        <>
          <Notes project={project} />
          <Composer project={project} />
        </>
      )}
    </div>
  );
}
