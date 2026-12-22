import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { Ellipsis, Pencil, Search, X } from "lucide-react";
import { IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { cuesOf } from "../../domain/captions";
import { formatCompact } from "../../domain/time";
import type { Cue } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { focusMenu, onMenuKeyDown } from "../../components/Menu";
import styles from "./TextPanel.module.css";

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
  onGenerate: () => void;
  onImport: () => void;
  autoBlocked: string | null;
  importBlocked: string | null;
}) {
  const api = useEditorApi();
  const seq = useEditor((s) => s.project!.sequence);
  const selected = useEditor((s) => s.selectedCueId);
  const [query, setQuery] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [menu, setMenu] = useState(false);
  const cues = cuesOf(seq);
  const locked = !!seq.captions?.locked;
  const shown = query ? cues.filter((c) => c.text.toLowerCase().includes(query.trim().toLowerCase())) : cues;
  const when = (c: Cue) => formatCompact(c.start, seq.fps);

  const select = (c: Cue) => {
    api.getState().selectCue(c.id);
    api.getState().seek(c.start);
  };
  const commit = (c: Cue, text: string) => {
    setEditing(null);
    const next = text.trim();
    if (next && next !== c.text) void api.getState().edit({ type: "cueText", cueId: c.id, text: next }, `Corrected the caption at ${when(c)}`, "Correct caption");
  };
  const edit = (c: Cue) => {
    if (locked) return api.getState().notify("The captions track is locked.");
    select(c);
    setEditing(c.id);
  };

  return (
    <section className={styles.transcript} aria-labelledby="captions-transcript">
      <div className={styles.transcriptHead}>
        <h3 id="captions-transcript" className={styles.heading}>
          Transcript
        </h3>
        <IconButton label={query === null ? "Search the transcript" : "Close search"} aria-pressed={query !== null} onClick={() => setQuery((q) => (q === null ? "" : null))}>
          {query === null ? <Search size={16} aria-hidden /> : <X size={16} aria-hidden />}
        </IconButton>
        <Popover
          open={menu}
          onClose={() => setMenu(false)}
          label="Caption options"
          placement="below"
          align="end"
          trigger={
            <IconButton label="Caption options" data-popover-trigger aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu((o) => !o)}>
              <Ellipsis size={16} aria-hidden />
            </IconButton>
          }
        >
          <div role="menu" aria-label="Caption options" className={styles.menu} ref={focusMenu} onKeyDown={onMenuKeyDown}>
            <button type="button" role="menuitem" className={styles.menuRow} disabled={!!autoBlocked} title={autoBlocked ?? undefined} onClick={() => (setMenu(false), onGenerate())}>
              Generate captions again
            </button>
            <button type="button" role="menuitem" className={styles.menuRow} disabled={!!importBlocked} title={importBlocked ?? undefined} onClick={() => (setMenu(false), onImport())}>
              Import SRT
            </button>
          </div>
        </Popover>
      </div>
      {query !== null && (
        <input
          className={styles.searchField}
          type="search"
          aria-label="Search the transcript"
          placeholder="Search"
          autoFocus
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), setQuery(null))}
        />
      )}
      {changed && (
        <p role="status" className={styles.changed}>
          Audio changed. Generate captions again.
        </p>
      )}
      <ul className={styles.lines} aria-label="Captions">
        {shown.map((c) => (
          <li key={c.id} className={styles.line} data-selected={c.id === selected || undefined}>
            <span className={styles.time}>{when(c)}</span>
            {editing === c.id ? (
              <CueEditor cue={c} label={`Caption at ${when(c)}`} onCommit={(t) => commit(c, t)} onCancel={() => setEditing(null)} />
            ) : (
              <>
                <button
                  type="button"
                  className={styles.lineText}
                  aria-current={c.id === selected || undefined}
                  aria-label={`${when(c)}, ${c.text}`}
                  onClick={() => select(c)}
                  onDoubleClick={() => edit(c)}
                  onKeyDown={(e) => {
                    // Enter corrects (18D); the click a button would make on Enter is skipped.
                    if (e.key === "Enter") {
                      e.preventDefault();
                      edit(c);
                    }
                  }}
                >
                  {c.text}
                </button>
                <IconButton label={`Correct the caption at ${when(c)}`} className={styles.pencil} disabled={locked} onClick={() => edit(c)}>
                  <Pencil size={14} aria-hidden />
                </IconButton>
              </>
            )}
          </li>
        ))}
      </ul>
      {query && !shown.length && <p className={styles.meta}>No lines match “{query.trim()}”.</p>}
    </section>
  );
}

/** One line's text in place. Timeline shortcuts never see these keys. */
function CueEditor({ cue, label, onCommit, onCancel }: { cue: Cue; label: string; onCommit: (text: string) => void; onCancel: () => void }) {
  const [text, setText] = useState(cue.text);
  const ref = useRef<HTMLTextAreaElement>(null);
  const done = useRef(false);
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
