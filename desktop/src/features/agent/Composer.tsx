import { useCallback, useId, useLayoutEffect, useMemo, useRef, useState, type DragEvent, type KeyboardEvent, type RefObject } from "react";
import { ArrowUp, AtSign, Check, MousePointerClick, Paperclip, Plus, X } from "lucide-react";
import { IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { DND_ASSET, DND_REFERENCE, readReferenceDrag, type AssetDragPayload } from "../../domain/dnd";
import type { ReferenceTarget } from "../../domain/types";
import { selectActiveChat, useEditor, useEditorApi } from "../../state/store";
import { clipTarget, describeTarget, mentionCandidates, mentionToken, toReference, type Mention } from "./references";
import { focusMenu, onMenuKeyDown, RoleIcon, TargetIcon } from "./shared";
import styles from "./AgentPanel.module.css";

const MAX_DRAFT_HEIGHT = 160;

export function Composer({ draftRef }: { draftRef: RefObject<HTMLTextAreaElement | null> }) {
  const api = useEditorApi();
  const chat = useEditor(selectActiveChat);
  const project = useEditor((s) => s.project);
  const selectedClipIds = useEditor((s) => s.selectedClipIds);
  const fps = project?.sequence.fps ?? 30;
  const draft = chat?.draft ?? "";
  const refs = chat?.draftReferences ?? [];

  const [caret, setCaret] = useState(0);
  const [dismissed, setDismissed] = useState<string | null>(null);
  const [highlight, setHighlight] = useState(0);
  const [dragging, setDragging] = useState(false);
  const pendingCaret = useRef<number | null>(null);
  const menuId = useId();

  const token = mentionToken(draft, caret);
  const tokenKey = token ? `${chat?.id}:${token.start}:${token.query}` : null;
  const candidates = useMemo(() => (token && project ? mentionCandidates(project, token.query) : []), [token?.query, project]);
  const menuOpen = token !== null && tokenKey !== dismissed;
  const active = Math.min(highlight, Math.max(0, candidates.length - 1));

  // Auto-grow the draft and restore the caret after programmatic edits.
  useLayoutEffect(() => {
    const el = draftRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, MAX_DRAFT_HEIGHT)}px`;
    if (pendingCaret.current !== null) {
      el.setSelectionRange(pendingCaret.current, pendingCaret.current);
      setCaret(pendingCaret.current);
      pendingCaret.current = null;
    }
  }, [draft, draftRef]);

  const syncCaret = () => setCaret(draftRef.current?.selectionStart ?? 0);

  const addTarget = useCallback((target: ReferenceTarget) => api.getState().addReference(toReference(target)), [api]);

  const choose = (m: Mention) => {
    if (!token) return;
    // Replace the "@query" token with the chip; collapse the doubled space it leaves.
    const before = draft.slice(0, token.start);
    let after = draft.slice(caret);
    if (/\s$/.test(before) && after.startsWith(" ")) after = after.slice(1);
    const next = before + after;
    pendingCaret.current = token.start;
    api.getState().setDraft(next);
    addTarget(m.target);
    setHighlight(0);
    draftRef.current?.focus();
  };

  const send = () => {
    const c = selectActiveChat(api.getState());
    if (!c || (!c.draft.trim() && c.draftReferences.length === 0)) return;
    setDismissed(null);
    void api.getState().send();
  };

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (menuOpen) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        if (candidates.length) setHighlight((active + (e.key === "ArrowDown" ? 1 : -1) + candidates.length) % candidates.length);
        return;
      }
      if ((e.key === "Enter" || e.key === "Tab") && candidates[active]) {
        e.preventDefault();
        choose(candidates[active]);
        return;
      }
      if (e.key === "Escape") {
        // Cancel the menu only: selection and transport stay as they were.
        e.preventDefault();
        e.stopPropagation();
        setDismissed(tokenKey);
        return;
      }
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      send();
    }
  };

  const toggleMention = () => {
    const el = draftRef.current;
    if (menuOpen) {
      setDismissed(tokenKey);
      el?.focus();
      return;
    }
    const at = el?.selectionStart ?? draft.length;
    const before = draft.slice(0, at);
    const insert = before === "" || /\s$/.test(before) ? "@" : " @";
    pendingCaret.current = at + insert.length;
    setDismissed(null);
    api.getState().setDraft(before + insert + draft.slice(at));
    el?.focus();
  };

  const accepts = (e: DragEvent) => {
    const types = Array.from(e.dataTransfer.types);
    return types.includes(DND_REFERENCE) || types.includes(DND_ASSET);
  };
  const onDragOver = (e: DragEvent<HTMLDivElement>) => {
    if (!accepts(e)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    if (!dragging) setDragging(true);
  };
  const onDragLeave = (e: DragEvent<HTMLDivElement>) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDragging(false);
  };
  const onDrop = (e: DragEvent<HTMLDivElement>) => {
    setDragging(false);
    if (!accepts(e)) return;
    e.preventDefault();
    // Dropping only adds a reference; the cut and the draft text stay as they are.
    const target = readReferenceDrag(e.dataTransfer);
    if (target) return addTarget(target);
    try {
      const { assetId } = JSON.parse(e.dataTransfer.getData(DND_ASSET)) as AssetDragPayload;
      const asset = project?.media.find((m) => m.id === assetId);
      if (asset) addTarget({ kind: "source", assetId, label: asset.name });
    } catch {
      /* not a payload we understand */
    }
  };

  // Offer the timeline selection without inserting it.
  const selectionTargets = useMemo(() => {
    if (!project) return [];
    return selectedClipIds
      .map((id) => project.sequence.clips.find((c) => c.id === id))
      .filter((c) => c !== undefined)
      .map((c) => clipTarget(project, c))
      .filter((t) => !refs.some((r) => r.target.kind === "clip" && t.kind === "clip" && r.target.clipId === t.clipId));
  }, [project, selectedClipIds, refs]);

  const empty = !draft.trim() && refs.length === 0;

  return (
    <div className={styles.composerWrap}>
      {selectionTargets.length > 0 && (
        <div className={styles.suggestions}>
          <button type="button" className={styles.suggestionChip} onClick={() => selectionTargets.forEach(addTarget)}>
            <Plus size={14} aria-hidden />
            <span className={styles.ellipsis}>
              Add selection{" "}
              <span className={styles.muted}>
                {selectionTargets.length === 1 ? describeTarget(selectionTargets[0]!, fps) : `${selectionTargets.length} clips`}
              </span>
            </span>
          </button>
        </div>
      )}
      <div
        className={[styles.composer, dragging && styles.dropCue].filter(Boolean).join(" ")}
        onDragOver={onDragOver}
        onDragEnter={onDragOver}
        onDragLeave={onDragLeave}
        onDrop={onDrop}
        data-testid="composer"
      >
        {refs.length > 0 && (
          <ul className={styles.chips} aria-label="References">
            {refs.map((r) => {
              const text = describeTarget(r.target, fps);
              return (
                <li key={r.id} className={styles.chip} title={text}>
                  <TargetIcon target={r.target} project={project} />
                  <span className={styles.ellipsis}>{text}</span>
                  <IconButton className={styles.chipRemove} label={`Remove ${r.target.label}`} onClick={() => api.getState().removeReference(r.id)}>
                    <X size={14} />
                  </IconButton>
                </li>
              );
            })}
          </ul>
        )}

        {menuOpen && (
          <MentionMenu
            id={menuId}
            candidates={candidates}
            active={active}
            onHover={setHighlight}
            onChoose={choose}
          />
        )}

        <textarea
          ref={draftRef}
          className={styles.draft}
          rows={1}
          aria-label="Request"
          placeholder={refs.length ? "Add to this request" : "Ask for an edit"}
          value={draft}
          aria-autocomplete="list"
          aria-controls={menuOpen ? menuId : undefined}
          aria-activedescendant={menuOpen && candidates[active] ? `${menuId}-${active}` : undefined}
          onChange={(e) => {
            api.getState().setDraft(e.target.value);
            setCaret(e.target.selectionStart);
            setHighlight(0);
          }}
          onSelect={syncCaret}
          onClick={syncCaret}
          onKeyUp={(e) => {
            if (!["ArrowUp", "ArrowDown", "Enter", "Tab", "Escape"].includes(e.key)) syncCaret();
          }}
          onKeyDown={onKeyDown}
        />

        <div className={styles.tools}>
          <IconButton className={styles.tool} label="Attaching files isn't available yet" disabled>
            <Paperclip size={16} />
          </IconButton>
          <IconButton className={styles.tool} label="Mention a clip, track or range" aria-pressed={menuOpen} onClick={toggleMention}>
            <AtSign size={16} />
          </IconButton>
          <ModelPicker />
          <EffortPicker />
          <button type="button" className={styles.send} aria-label="Send" title="Send" disabled={empty} onClick={send}>
            <ArrowUp size={16} aria-hidden />
          </button>
        </div>
      </div>
    </div>
  );
}

function MentionMenu({
  id,
  candidates,
  active,
  onHover,
  onChoose,
}: {
  id: string;
  candidates: Mention[];
  active: number;
  onHover: (i: number) => void;
  onChoose: (m: Mention) => void;
}) {
  return (
    <div className={styles.mentionMenu}>
      <ul id={id} role="listbox" aria-label="Mention" className={styles.mentionList}>
        {candidates.length === 0 && <li className={styles.mentionEmpty}>No matching clips, tracks or ranges</li>}
        {candidates.map((m, i) => (
          <li
            key={m.key}
            id={`${id}-${i}`}
            role="option"
            aria-selected={i === active}
            className={styles.mentionRow}
            // Keep focus in the draft while choosing with the pointer.
            onMouseDown={(e) => e.preventDefault()}
            onMouseEnter={() => onHover(i)}
            onClick={() => onChoose(m)}
          >
            <span className={styles.mentionThumb} aria-hidden>
              {m.kind === "clip" && m.thumb ? <Thumb src={m.thumb} /> : m.kind === "range" ? <TargetIcon target={m.target} project={null} size={16} /> : <RoleIcon role={m.kind === "clip" ? m.track?.role : m.track.role} size={16} />}
            </span>
            <span className={[styles.mentionName, styles.ellipsis].join(" ")}>
              {m.name}
              {m.kind === "clip" && m.track && <span className={styles.mentionTrack}> {m.track.ref}</span>}
            </span>
            <span className={styles.mentionDetail}>{m.detail}</span>
          </li>
        ))}
      </ul>
      <div className={styles.mentionRule} />
      <button type="button" className={styles.pickRow} disabled title="Coming soon" onMouseDown={(e) => e.preventDefault()}>
        <MousePointerClick size={16} aria-hidden />
        Pick on timeline
      </button>
    </div>
  );
}

function Thumb({ src }: { src: string }) {
  const [failed, setFailed] = useState(false);
  if (failed) return null;
  return <img src={src} alt="" onError={() => setFailed(true)} />;
}

function ModelPicker() {
  const api = useEditorApi();
  const models = useEditor((s) => s.connection?.models);
  const modelId = useEditor((s) => s.modelId);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  const current = models?.find((m) => m.id === modelId);
  if (!models?.length) return null;
  return (
    <Popover
      open={open}
      onClose={close}
      label="Model"
      trigger={
        <button
          type="button"
          data-popover-trigger
          className={styles.textTool}
          aria-haspopup="menu"
          aria-expanded={open}
          aria-label={`Model: ${current?.label ?? "None"}`}
          onClick={() => setOpen((o) => !o)}
        >
          {current?.label ?? "Choose model"}
        </button>
      }
    >
      <div role="menu" aria-label="Model" className={styles.modelMenu} ref={focusMenu} onKeyDown={onMenuKeyDown}>
        {models.map((m) => (
          <button
            key={m.id}
            type="button"
            role="menuitemradio"
            aria-checked={m.id === modelId}
            className={styles.menuRow}
            onClick={() => {
              api.getState().setModel(m.id);
              setOpen(false);
            }}
          >
            <span className={styles.checkSlot}>{m.id === modelId && <Check size={14} aria-hidden />}</span>
            <span className={[styles.menuName, styles.ellipsis].join(" ")}>{m.label}</span>
            <span className={styles.menuProvider}>{m.provider}</span>
          </button>
        ))}
      </div>
    </Popover>
  );
}

function EffortPicker() {
  const api = useEditorApi();
  const efforts = useEditor((s) => s.connection?.models.find((m) => m.id === s.modelId)?.efforts);
  const effort = useEditor((s) => s.effort);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  if (!efforts?.length) return null;
  return (
    <Popover
      open={open}
      onClose={close}
      label="Effort"
      trigger={
        <button
          type="button"
          data-popover-trigger
          className={styles.textTool}
          aria-haspopup="menu"
          aria-expanded={open}
          aria-label={`Effort: ${effort ?? "Default"}`}
          onClick={() => setOpen((o) => !o)}
        >
          {effort ?? "Effort"}
        </button>
      }
    >
      <div role="menu" aria-label="Effort" className={styles.effortMenu} ref={focusMenu} onKeyDown={onMenuKeyDown}>
        {efforts.map((level) => (
          <button
            key={level}
            type="button"
            role="menuitemradio"
            aria-checked={level === effort}
            className={styles.menuRow}
            onClick={() => {
              api.getState().setEffort(level);
              setOpen(false);
            }}
          >
            <span className={styles.checkSlot}>{level === effort && <Check size={14} aria-hidden />}</span>
            <span className={styles.menuName}>{level}</span>
          </button>
        ))}
      </div>
    </Popover>
  );
}
