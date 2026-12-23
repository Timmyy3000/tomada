import { Fragment, useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { ArrowUp, AtSign, Gauge, MousePointerClick, Plus } from "lucide-react";
import { IconButton } from "../../components/Button";
import { Chip } from "../../components/Chip";
import { Popover } from "../../components/Popover";
import { Tabs } from "../../components/Tabs";
import { useDropZone } from "../../app/dnd/itemDrag";
import type { AgentModel, ReferenceTarget } from "../../domain/types";
import { agentWorking } from "../../domain/agent";
import { modelName, shortModelName } from "../../../agent-host/modelName";
import { providerOf, selectActiveChat, useEditor, useEditorApi } from "../../state/store";
import { chipText, clipTarget, describeTarget, mentionCandidates, mentionToken, shiftAnchor, toReference, type Mention } from "./references";
import { Menu, MenuHeading, MenuItem, MenuSeparator } from "../../components/Menu";
import { ClaudeMark, CodexMark } from "../settings/providerMarks";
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
  const candidates = useMemo(() => (token && project ? mentionCandidates(project, token.query, api.getState().frame) : []), [token?.query, project, api]);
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
    setAnnouncement("Picking on the timeline. Click anything on it, or drag a range. Esc to cancel.");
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
  const unconnected = useEditor((s) => s.connection?.status === "disconnected");

  return (
    <div className={styles.composerWrap}>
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
      <div
        className={[styles.composer, dragging && styles.dropCue].filter(Boolean).join(" ")}
        data-drop-zone="composer"
        data-testid="composer"
        // The empty part of the box is part of the field.
        onMouseDown={(e) => {
          if (e.target !== e.currentTarget) return;
          e.preventDefault();
          draftRef.current?.focus();
        }}
      >
        {(refs.length > 0 || selectionTargets.length > 0) && (
          <div className={styles.chips}>
            {refs.length > 0 && (
              <ul className={styles.refs} aria-label="References">
                {refs.map((r) => {
                  const text = describeTarget(r.target, fps);
                  return (
                    <li key={r.id} title={text}>
                      <Chip icon={<TargetIcon target={r.target} project={project} size={13} />} removeLabel={`Remove ${r.target.label}`} onRemove={() => api.getState().removeReference(r.id)}>
                        {chipText(r.target, fps)}
                      </Chip>
                    </li>
                  );
                })}
              </ul>
            )}
            {selectionTargets.length > 0 && (
              <button type="button" className={styles.addSelection} title="Add what is selected on the timeline" onClick={() => selectionTargets.forEach(addTarget)}>
                <Chip quiet icon={<Plus size={13} aria-hidden />}>
                  Add {selectionTargets.length === 1 ? chipText(selectionTargets[0]!, fps) : `${selectionTargets.length} clips`}
                </Chip>
              </button>
            )}
          </div>
        )}

        <textarea
          ref={draftRef}
          className={styles.draft}
          rows={1}
          aria-label="Request"
          placeholder={unconnected ? "Write now, send once an agent is connected" : working || refs.length ? "Add to this request" : "Ask for an edit"}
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
          <IconButton
            className={picking ? styles.toolActive : undefined}
            label={picking ? "Picking on the timeline. Press to cancel" : "Point at a clip or range"}
            aria-pressed={menuOpen || picking}
            onClick={toggleMention}
          >
            <AtSign size={17} />
          </IconButton>
          <ModelAndEffort />
          {working ? (
            <button type="button" className={styles.send} aria-label="Stop" title="Stop" onClick={() => api.getState().stopAgent()}>
              <span className={styles.square} aria-hidden />
            </button>
          ) : (
            <button type="button" className={styles.send} data-kind="send" aria-label="Send" title={unconnected ? "Connect an agent to send" : "Send"} disabled={empty || unconnected} onClick={send}>
              <ArrowUp size={17} strokeWidth={2.2} aria-hidden />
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

const headingOf = (m: Mention) => (m.kind === "range" ? "Range" : m.kind === "track" ? "Tracks" : m.atPlayhead ? "At the playhead" : "On the timeline");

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
  // The arrow keys go past what the list shows at once.
  useEffect(() => {
    // In braces: browsers may answer with a promise, which React would take for the clean-up.
    document.getElementById(active === pickIndex ? `${id}-pick` : `${id}-${active}`)?.scrollIntoView?.({ block: "nearest" });
  }, [id, active, pickIndex]);
  return (
    <div id={id} role="listbox" aria-label="Mention" className={styles.mentionMenu}>
      <OverlayScroll as="ul" role="group" aria-label="Clips, tracks and ranges" className={styles.mentionList}>
        {candidates.length === 0 && <li className={styles.mentionEmpty}>No matching clips, tracks or ranges</li>}
        {candidates.map((m, i) => (
          <Fragment key={m.key}>
            {headingOf(m) !== (i > 0 ? headingOf(candidates[i - 1]!) : null) && (
              <li role="presentation" className={styles.mentionHeading}>
                {headingOf(m)}
              </li>
            )}
            <li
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
          </Fragment>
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
        Pick on the timeline
      </div>
    </div>
  );
}

function Thumb({ src }: { src: string }) {
  const [failed, setFailed] = useState(false);
  if (failed) return null;
  return <img src={src} alt="" onError={() => setFailed(true)} />;
}

/** The model a provider's default is now, where its label doesn't say. */
const standsFor = (m: AgentModel) => {
  const name = m.isDefault && m.detail ? modelName(m.detail) : m.label;
  return name === m.label ? undefined : name;
};

/** Whose model it is: always beside its name, which doesn't say. */
function MakerMark({ model }: { model: AgentModel }) {
  const Mark = model.provider === "Codex" ? CodexMark : ClaudeMark;
  return <Mark size={14} />;
}

/** An effort level as shown; the provider's own word goes to it. */
const effortLabel = (level: string) => (level === "xhigh" ? "Extra high" : level.charAt(0).toUpperCase() + level.slice(1));
/** The value of "whatever the provider runs it at" among the levels. */
const OWN = "";

/** The model and its effort, named by two buttons that open the same choices, each at its own part. */
function ModelAndEffort() {
  const api = useEditorApi();
  const models = useEditor((s) => s.connection?.models);
  const modelId = useEditor((s) => s.modelId);
  const effort = useEditor((s) => s.effort);
  const lists = useEditor((s) => s.modelLists);
  const [open, setOpen] = useState<"model" | "effort" | null>(null);
  const baseId = useId();
  const close = useCallback(() => setOpen(null), []);
  const efforts = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (open === "effort") efforts.current?.querySelector<HTMLElement>('[aria-checked="true"]')?.focus();
  }, [open]);
  if (!models?.length) return null;
  const current = models.find((m) => m.id === modelId);
  const providers = [...new Set(models.map((m) => m.provider))];
  const name = current && (standsFor(current) ?? current.label);
  // A provider that doesn't say what it runs the model at: leaving it alone is a choice too.
  const levels = current?.efforts.length ? (current.defaultEffort ? current.efforts : [OWN, ...current.efforts]) : [];
  const shown = effort === null ? "Default" : effortLabel(effort);
  const toggle = (part: "model" | "effort") => {
    if (open === null) api.getState().loadModels();
    setOpen((o) => (o === part ? null : part));
  };
  return (
    <Popover
      open={open !== null}
      onClose={close}
      label="Model and effort"
      offset={4}
      trigger={
        <>
          <button
            type="button"
            data-popover-trigger={open === "effort" ? undefined : ""}
            className={styles.textTool}
            aria-haspopup="dialog"
            aria-expanded={open === "model"}
            aria-label={`Model: ${name ?? "None"}`}
            title={current?.detail ?? name}
            onClick={() => toggle("model")}
          >
            {current && <MakerMark model={current} />}
            <span className={styles.ellipsis}>{name ? shortModelName(name) : "Choose model"}</span>
          </button>
          {levels.length > 0 && (
            <button
              type="button"
              data-popover-trigger={open === "effort" ? "" : undefined}
              className={styles.textTool}
              aria-haspopup="dialog"
              aria-expanded={open === "effort"}
              aria-label={`Effort: ${shown}`}
              onClick={() => toggle("effort")}
            >
              <Gauge size={14} aria-hidden />
              {effort === null ? "Effort" : shown}
            </button>
          )}
        </>
      }
    >
      <div className={styles.choices}>
        <OverlayScroll>
          <Menu label="Model">
            {providers.map((provider, i) => {
              const rows = models.filter((m) => m.provider === provider);
              const owner = providerOf(rows[0]!.id);
              const list = owner && lists[owner];
              return (
                <div key={provider} role="group" aria-labelledby={`${baseId}-${i}`}>
                  <MenuHeading id={`${baseId}-${i}`}>{provider}</MenuHeading>
                  {rows.map((m) => {
                    const now = standsFor(m);
                    return (
                      <MenuItem
                        key={m.id}
                        radio
                        checked={m.id === modelId}
                        icon={<MakerMark model={m} />}
                        detail={now && shortModelName(now)}
                        aria-label={now ? `${m.label}, ${now}` : m.label}
                        title={m.detail}
                        onClick={() => {
                          api.getState().setModel(m.id);
                          close();
                        }}
                      >
                        {shortModelName(m.label)}
                      </MenuItem>
                    );
                  })}
                  {(list === "loading" || list === "failed") && (
                    <p className={styles.menuNote} role="status">
                      {list === "loading" ? "Loading models…" : "Couldn’t get the model list."}
                    </p>
                  )}
                </div>
              );
            })}
          </Menu>
        </OverlayScroll>
        {levels.length > 0 && (
          <div ref={efforts}>
            <MenuSeparator />
            <MenuHeading>Effort</MenuHeading>
            <Tabs
              choice
              label="Effort"
              className={styles.efforts}
              value={effort ?? OWN}
              options={levels.map((l) => ({ value: l, label: l === OWN ? "Default" : effortLabel(l) }))}
              onChange={(l) => api.getState().setEffort(l === OWN ? null : l)}
            />
          </div>
        )}
      </div>
    </Popover>
  );
}
