import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { ArrowUp, AtSign, Check, MousePointerClick, Paperclip, Plus, Square, X } from "lucide-react";
import { IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { useDropZone } from "../../app/dnd/itemDrag";
import type { AgentModel, ReferenceTarget } from "../../domain/types";
import { agentWorking } from "../../domain/agent";
import { providerOf, selectActiveChat, useEditor, useEditorApi } from "../../state/store";
import { clipTarget, describeTarget, mentionCandidates, mentionToken, shiftAnchor, toReference, type Mention } from "./references";
import { focusMenu, onMenuKeyDown } from "../../components/Menu";
import { RoleIcon, TargetIcon } from "./shared";
import styles from "./AgentPanel.module.css";
import { OverlayScroll } from "../../components/OverlayScroll";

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
  const [announcement, setAnnouncement] = useState("");
  const pendingCaret = useRef<number | null>(null);
  const menuId = useId();
  const picking = useEditor((s) => s.picking !== null && s.picking.chatId === chat?.id);
  /**
   * The pick in progress: where its arming "@" is, kept up to date as the draft
   * changes (null once the user deletes it), and the draft it was last seen in.
   */
  const pickStart = useRef<{ at: number | null; seen: string } | null>(null);
  // Follow edits made while picking so the "@" can be found again, wherever it moved.
  useEffect(() => {
    const p = pickStart.current;
    if (!p || p.seen === draft) return;
    p.at = p.at === null ? null : shiftAnchor(p.seen, draft, p.at);
    p.seen = draft;
  }, [draft]);

  const token = mentionToken(draft, caret);
  const tokenKey = token ? `${chat?.id}:${token.start}:${token.query}` : null;
  const candidates = useMemo(() => (token && project ? mentionCandidates(project, token.query) : []), [token?.query, project]);
  const menuOpen = token !== null && tokenKey !== dismissed && !picking;
  // The last highlightable row is "Pick on timeline".
  const rowCount = candidates.length + 1;
  const active = Math.min(highlight, rowCount - 1);
  const pickActive = active === candidates.length;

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

  /**
   * Arm picking from the @ list. The "@query" text typed after the "@" is removed but the
   * bare "@" stays, as in the design ("Cut the pause in @"). A completed pick replaces that
   * "@" with the chip; a cancelled pick leaves it as typed.
   */
  const startPick = () => {
    if (!token || !chat) return;
    const before = draft.slice(0, token.start + 1);
    const next = before + draft.slice(caret);
    if (next !== draft) {
      pendingCaret.current = token.start + 1;
      api.getState().setDraft(next);
    }
    pickStart.current = { at: token.start, seen: next };
    setHighlight(0);
    setAnnouncement("Picking on the timeline. Click a clip or drag a range. Esc to cancel.");
    api.getState().startPick();
    draftRef.current?.focus();
  };

  // When picking ends (completed on the timeline, or cancelled), report it and return to the draft.
  const wasPicking = useRef(picking);
  useEffect(() => {
    if (wasPicking.current === picking) return;
    wasPicking.current = picking;
    if (picking) {
      pickStart.current ??= { at: null, seen: draft };
      return;
    }
    const start = pickStart.current;
    pickStart.current = null;
    const st = api.getState();
    const c = selectActiveChat(st);
    const el = draftRef.current;
    if (!c || !el) return;
    // Bring the anchor up to date with any edit not yet seen by the tracking effect.
    const i = start && start.at !== null ? shiftAnchor(start.seen, c.draft, start.at) : null;
    const result = st.lastPick?.chatId === c.id ? st.lastPick : null;
    let at = el.selectionStart;
    if (result && result.outcome !== "cancelled" && result.target) {
      const what = describeTarget(result.target, fps);
      setAnnouncement(result.outcome === "added" ? `Added ${what}` : `Already attached: ${what}`);
      // The chip (new or existing) stands in for the "@" that armed the pick, if it's still there.
      if (i !== null && c.draft[i] === "@") {
        if (at > i) at -= 1;
        // The layout effect places the caret once the shorter draft renders.
        pendingCaret.current = at;
        st.setDraft(c.draft.slice(0, i) + c.draft.slice(i + 1));
      }
    } else {
      setAnnouncement("Picking cancelled");
      // Leave the "@" as typed, but don't reopen the list under the caret.
      const t = mentionToken(c.draft, at);
      if (t) setDismissed(`${c.id}:${t.start}:${t.query}`);
    }
    el.focus();
    el.setSelectionRange(at, at);
    setCaret(at);
  }, [picking, api, draftRef, fps, refs]);

  // This composer belongs to one chat. If it goes away mid-pick (new chat, switch), end the pick.
  const pickingNow = useRef(picking);
  pickingNow.current = picking;
  useEffect(
    () => () => {
      if (pickingNow.current) api.getState().cancelPick();
    },
    [api],
  );

  // Sending while picking cancels the pick first, so a late pick can't land in the next draft.
  const send = () => {
    const c = selectActiveChat(api.getState());
    if (!c || (!c.draft.trim() && c.draftReferences.length === 0) || agentWorking(c.messages)) return;
    if (picking) api.getState().cancelPick();
    setDismissed(null);
    void api.getState().send();
  };

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (picking && e.key === "Escape") {
      // Esc ends picking before anything else (menu, expanded viewer).
      e.preventDefault();
      e.stopPropagation();
      api.getState().cancelPick();
      return;
    }
    if (menuOpen) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        setHighlight((active + (e.key === "ArrowDown" ? 1 : -1) + rowCount) % rowCount);
        return;
      }
      if (e.key === "Enter" || e.key === "Tab") {
        e.preventDefault();
        if (pickActive) startPick();
        else if (candidates[active]) choose(candidates[active]);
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
    if (picking) {
      api.getState().cancelPick();
      return;
    }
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

  // Timeline clips, tracks, ranges and Media items dragged here become references (pointer drags, see app/dnd).
  useDropZone("composer", {
    over: (item) => {
      if (item.kind !== "reference" && item.kind !== "asset") return null;
      setDragging(true);
      return { ok: true };
    },
    leave: () => setDragging(false),
    drop: (item) => {
      setDragging(false);
      // Dropping only adds a reference; the cut and the draft text stay as they are.
      if (item.kind === "reference") return addTarget(item.target);
      if (item.kind !== "asset") return;
      const asset = project?.media.find((m) => m.id === item.assetId);
      if (asset) addTarget({ kind: "source", assetId: asset.id, label: asset.name });
    },
  });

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
  // One turn at a time: while the agent works, the draft can be written and Send becomes Stop.
  const working = useEditor((s) => agentWorking(selectActiveChat(s)?.messages ?? []));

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
        data-drop-zone="composer"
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
            onPick={startPick}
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
          aria-activedescendant={menuOpen ? (pickActive ? `${menuId}-pick` : `${menuId}-${active}`) : undefined}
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
          <IconButton
            className={[styles.tool, picking && styles.toolActive].filter(Boolean).join(" ")}
            label={picking ? "Picking on the timeline. Press to cancel" : "Point at a clip or range"}
            aria-pressed={menuOpen || picking}
            onClick={toggleMention}
          >
            <AtSign size={16} />
          </IconButton>
          <ModelPicker />
          <EffortPicker />
          {working ? (
            <button type="button" className={styles.send} aria-label="Stop" title="Stop" onClick={() => api.getState().stopAgent()}>
              <Square size={12} fill="currentColor" aria-hidden />
            </button>
          ) : (
            <button type="button" className={styles.send} aria-label="Send" title="Send" disabled={empty} onClick={send}>
              <ArrowUp size={16} aria-hidden />
            </button>
          )}
        </div>
      </div>
      <div role="status" aria-live="polite" className="visually-hidden" data-testid="pick-status">
        {announcement}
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
  onPick,
}: {
  id: string;
  candidates: Mention[];
  active: number;
  onHover: (i: number) => void;
  onChoose: (m: Mention) => void;
  onPick: () => void;
}) {
  const pickIndex = candidates.length;
  return (
    <div id={id} role="listbox" aria-label="Mention" className={styles.mentionMenu}>
      <OverlayScroll as="ul" role="group" aria-label="Clips, tracks and ranges" className={styles.mentionList}>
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
      </OverlayScroll>
      <div className={styles.mentionRule} aria-hidden />
      <div
      id={`${id}-pick`}
      role="option"
      aria-selected={active === pickIndex}
      className={styles.pickRow}
      onMouseDown={(e) => e.preventDefault()}
      onMouseEnter={() => onHover(pickIndex)}
      onClick={onPick}
    >
      <span className={styles.pickIcon} aria-hidden>
        <MousePointerClick size={16} />
      </span>
      Pick on timeline
      </div>
    </div>
  );
}

function Thumb({ src }: { src: string }) {
  const [failed, setFailed] = useState(false);
  if (failed) return null;
  return <img src={src} alt="" onError={() => setFailed(true)} />;
}

/** The name on the button: the model's own, or the exact model where the name doesn't say which version it is. */
const exactName = (m: AgentModel) => (m.detail && !m.isDefault && !/\d/.test(m.label) ? m.detail : m.label);

function ModelPicker() {
  const api = useEditorApi();
  const models = useEditor((s) => s.connection?.models);
  const modelId = useEditor((s) => s.modelId);
  const lists = useEditor((s) => s.modelLists);
  const [open, setOpen] = useState(false);
  const baseId = useId();
  const close = useCallback(() => setOpen(false), []);
  const current = models?.find((m) => m.id === modelId);
  if (!models?.length) return null;
  const providers = [...new Set(models.map((m) => m.provider))];
  const name = current ? exactName(current) : null;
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
          aria-label={`Model: ${name ?? "None"}`}
          title={name ?? undefined}
          onClick={() => {
            if (!open) api.getState().loadModels();
            setOpen((o) => !o);
          }}
        >
          {name ?? "Choose model"}
        </button>
      }
    >
      <div role="menu" aria-label="Model" className={styles.modelMenu} ref={focusMenu} onKeyDown={onMenuKeyDown}>
        {providers.map((provider, i) => {
          const rows = models.filter((m) => m.provider === provider);
          const owner = providerOf(rows[0]!.id);
          const list = owner && lists[owner];
          return (
            <div key={provider} role="group" aria-labelledby={`${baseId}-${i}`} className={styles.menuGroup}>
              <p id={`${baseId}-${i}`} className={styles.menuGroupLabel}>
                {provider}
              </p>
              {rows.map((m) => (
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
                  {m.detail && <span className={styles.menuDetail}>{m.detail}</span>}
                </button>
              ))}
              {(list === "loading" || list === "failed") && (
                <p className={styles.menuNote} role="status">
                  {list === "loading" ? "Loading models…" : "Couldn't get the model list."}
                </p>
              )}
            </div>
          );
        })}
      </div>
    </Popover>
  );
}

/** An effort level as shown; the provider's own word goes to it. */
const effortLabel = (level: string) => (level === "xhigh" ? "Extra high" : level.charAt(0).toUpperCase() + level.slice(1));

function EffortPicker() {
  const api = useEditorApi();
  const model = useEditor((s) => s.connection?.models.find((m) => m.id === s.modelId));
  const effort = useEditor((s) => s.effort);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  if (!model?.efforts.length) return null;
  // A provider that doesn't say what it runs the model at: leaving it alone is a choice too.
  const levels: (string | null)[] = model.defaultEffort ? model.efforts : [null, ...model.efforts];
  const shown = effort === null ? "Default" : effortLabel(effort);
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
          aria-label={`Effort: ${shown}`}
          onClick={() => setOpen((o) => !o)}
        >
          {effort === null ? "Effort" : shown}
        </button>
      }
    >
      <div role="menu" aria-label="Effort" className={styles.effortMenu} ref={focusMenu} onKeyDown={onMenuKeyDown}>
        {levels.map((level) => (
          <button
            key={level ?? "default"}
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
            <span className={styles.menuName}>{level === null ? "Default" : effortLabel(level)}</span>
          </button>
        ))}
      </div>
    </Popover>
  );
}
