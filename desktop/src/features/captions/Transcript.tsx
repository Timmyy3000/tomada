import { memo, useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Ellipsis, EyeOff, Eye, FileUp, Pencil, RefreshCw, Search, Type } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Menu, MenuItem, MenuSeparator } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { TextField } from "../../components/TextField";
import { cueAt, cuesOf } from "../../domain/captions";
import { formatCompact } from "../../domain/time";
import type { Cue, Id } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { Foot, HeadActions } from "../media/library";
import { showInProperties } from "../properties/parts";
import styles from "./CaptionsPanel.module.css";

/**
 * 18C/D: the captions as lines. A click selects a line and moves the playhead to its start; Enter, a double-click or
 * the pencil corrects its text (Enter commits, Shift+Enter breaks the line, Escape cancels). Search filters lines.
 */
export function Transcript({
  changed,
  onGenerate,
  onImport,
  autoBlocked,
  importBlocked,
}: {
  changed: boolean;
  /** Null where this app can't transcribe. */
  onGenerate: (() => void) | null;
  onImport: () => void;
  autoBlocked: string | null;
  importBlocked: string | null;
}) {
  const api = useEditorApi();
  const seq = useEditor((s) => s.project!.sequence);
  const selected = useEditor((s) => s.selectedCueId);
  // The line being said. An id, so nothing is drawn again until it is another one.
  const now = useEditor((s) => (s.playTarget === "timeline" && s.project ? cueAt(s.project.sequence, s.frame)?.id : undefined));
  const [query, setQuery] = useState<string | null>(null);
  const [editing, setEditing] = useState<Id | null>(null);
  const [menu, setMenu] = useState(false);
  const closeMenu = useCallback(() => setMenu(false), []);
  const cues = cuesOf(seq);
  const locked = !!seq.captions?.locked;
  const hidden = !!seq.captions?.hidden;
  const shown = query ? cues.filter((c) => c.text.toLowerCase().includes(query.trim().toLowerCase())) : cues;
  const from = (go: () => void) => () => {
    setMenu(false);
    go();
  };

  return (
    <section className={styles.transcript} aria-labelledby="captions-transcript">
      <h3 id="captions-transcript" className="visually-hidden">
        Transcript
      </h3>
      <HeadActions>
        <IconButton label={query === null ? "Search the transcript" : "Close search"} aria-expanded={query !== null} onClick={() => setQuery((q) => (q === null ? "" : null))}>
          <Search size={16} aria-hidden />
        </IconButton>
        <Popover
          open={menu}
          onClose={closeMenu}
          label="Caption options"
          placement="below"
          offset={-140}
          gap={3}
          trigger={
            <IconButton label="Caption options" data-popover-trigger aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu((o) => !o)}>
              <Ellipsis size={17} aria-hidden />
            </IconButton>
          }
        >
          <Menu label="Caption options" className={styles.menu}>
            {onGenerate && (
              <MenuItem icon={<RefreshCw size={15} />} reason={autoBlocked} onClick={from(onGenerate)}>
                Generate again
              </MenuItem>
            )}
            <MenuItem icon={<FileUp size={15} />} reason={importBlocked} onClick={from(onImport)}>
              Import SRT
            </MenuItem>
            <MenuSeparator />
            <MenuItem
              icon={<Type size={15} />}
              onClick={from(() => {
                // Properties shows the style of the picked caption, and of all of them.
                const s = api.getState();
                if (!cues.some((c) => c.id === s.selectedCueId)) s.selectCue(now ?? cues[0]!.id);
                showInProperties("style");
              })}
            >
              Style in Properties
            </MenuItem>
            <MenuItem
              icon={hidden ? <Eye size={15} /> : <EyeOff size={15} />}
              onClick={from(() => void api.getState().edit({ type: "captionTrack", patch: { hidden: !hidden } }, hidden ? "Showed captions" : "Hid captions", hidden ? "Show captions" : "Hide captions"))}
            >
              {hidden ? "Show captions" : "Hide captions"}
            </MenuItem>
          </Menu>
        </Popover>
      </HeadActions>
      {query !== null && (
        <div className={styles.search}>
          <TextField
            label="Search the transcript"
            placeholder="Search"
            icon={<Search size={15} />}
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onClear={() => setQuery("")}
            onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), setQuery(null))}
          />
        </div>
      )}
      <ul className={styles.lines} aria-label="Captions">
        {shown.map((c) => (
          <Line key={c.id} cue={c} fps={seq.fps} selected={c.id === selected} now={c.id === now} editing={c.id === editing} locked={locked} setEditing={setEditing} />
        ))}
        {query && !shown.length && <li className={styles.note}>No lines match “{query.trim()}”.</li>}
      </ul>
      {editing ? (
        <Foot>
          <p>Enter saves. Shift + Enter starts a new line. Esc puts it back.</p>
        </Foot>
      ) : (
        changed && (
          <Foot
            role="status"
            tall
            actions={
              onGenerate && (
                <Button disabled={!!autoBlocked} title={autoBlocked ?? undefined} onClick={onGenerate}>
                  Generate again
                </Button>
              )
            }
          >
            <p className={styles.changed}>The voices have changed since these lines were written.</p>
          </Foot>
        )
      )}
    </section>
  );
}

/** One caption. Drawn again only when it changes itself: a long film has a thousand, and the playhead goes past them. */
const Line = memo(function Line({ cue: c, fps, selected, now, editing, locked, setEditing }: { cue: Cue; fps: number; selected: boolean; now: boolean; editing: boolean; locked: boolean; setEditing: (id: Id | null) => void }) {
  const api = useEditorApi();
  const when = formatCompact(c.start, fps);
  const select = () => {
    api.getState().selectCue(c.id);
    api.getState().seek(c.start);
  };
  const edit = () => {
    if (locked) return api.getState().notify("The captions track is locked.");
    select();
    setEditing(c.id);
  };
  const commit = (text: string) => {
    setEditing(null);
    const next = text.trim();
    if (next && next !== c.text) void api.getState().edit({ type: "cueText", cueId: c.id, text: next }, `Corrected the caption at ${when}`, "Correct caption");
  };
  return (
    <li className={styles.line} data-selected={selected || undefined} data-now={now || undefined} data-editing={editing || undefined}>
      <span className={styles.time}>{when}</span>
      {editing ? (
        <CueEditor cue={c} label={`Caption at ${when}`} onCommit={commit} onCancel={() => setEditing(null)} />
      ) : (
        <>
          <button
            type="button"
            className={styles.lineText}
            aria-current={selected || undefined}
            aria-label={`${when}, ${c.text}`}
            onClick={select}
            onDoubleClick={edit}
            onKeyDown={(e) => {
              // Enter corrects (18D); the click a button would make on Enter is skipped.
              if (e.key === "Enter") {
                e.preventDefault();
                edit();
              }
            }}
          >
            {c.text}
          </button>
          <IconButton label={`Correct the caption at ${when}`} className={styles.pencil} disabled={locked} onClick={edit}>
            <Pencil size={14} aria-hidden />
          </IconButton>
        </>
      )}
    </li>
  );
});

/** One line's text in place. Timeline shortcuts never see these keys. */
function CueEditor({ cue, label, onCommit, onCancel }: { cue: Cue; label: string; onCommit: (text: string) => void; onCancel: () => void }) {
  const api = useEditorApi();
  const [text, setText] = useState(cue.text);
  const ref = useRef<HTMLTextAreaElement>(null);
  const done = useRef(false);
  const now = useRef({ text, onCommit, onCancel });
  now.current = { text, onCommit, onCancel };
  // It is saved before the app closes or shows another version, and let go of when another film takes this one's place.
  useEffect(() => {
    const left = () => (done.current || now.current.text === cue.text ? null : now.current.text);
    const end = (how: () => void) => {
      done.current = true;
      how();
    };
    return api.getState().holdDraft(
      async () => void (left() !== null && end(() => now.current.onCommit(now.current.text))),
      left,
      () => end(() => now.current.onCancel()),
    );
  }, [api, cue.text]);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  }, []);
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    e.stopPropagation();
    // Enter that confirms an IME composition is the composition's, not a commit.
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape") {
      e.preventDefault();
      done.current = true;
      onCancel();
    } else if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      done.current = true;
      onCommit(text);
    }
  };
  return (
    <textarea
      ref={ref}
      className={styles.editor}
      aria-label={label}
      rows={Math.max(1, text.split("\n").length)}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onKeyDown={onKeyDown}
      // Leaving the field keeps what was typed, as Enter does.
      onBlur={() => !done.current && onCommit(text)}
    />
  );
}
