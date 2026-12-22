import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { ArrowDown, AudioLines, Check, CircleAlert, Ellipsis, Info, MessageSquare, MessagesSquare, Pencil, Plus, Scissors, Search } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { PROVIDER_LABEL } from "../../adapter/agent";
import type { AgentConnection, ChatMessage } from "../../domain/types";
import { selectActiveChat, useEditor, useEditorApi } from "../../state/store";
import { AgentTurn, changedNothing } from "./AgentTurn";
import { Answer } from "./Answer";
import { Composer } from "./Composer";
import { describeTarget } from "./references";
import { Menu, MenuItem } from "../../components/Menu";
import { TextField } from "../../components/TextField";
import styles from "./AgentPanel.module.css";
import { OverlayScroll } from "../../components/OverlayScroll";

/** Previous chats and New chat, rendered by the shell in the dock header. */
export function AgentHeaderActions() {
  const api = useEditorApi();
  return (
    <>
      <ChatHistory />
      <IconButton label="New chat" onClick={() => api.getState().newChat()}>
        <Plus size={18} />
      </IconButton>
    </>
  );
}

function ChatHistory() {
  const api = useEditorApi();
  const chats = useEditor((s) => s.chats);
  const activeChatId = useEditor((s) => s.activeChatId);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState(0);
  const close = useCallback(() => setOpen(false), []);
  const listId = useId();

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return q ? chats.filter((c) => c.title.toLowerCase().includes(q)) : chats;
  }, [chats, query]);
  const active = Math.min(highlight, Math.max(0, filtered.length - 1));

  useEffect(() => {
    if (open) document.getElementById(`${listId}-${active}`)?.scrollIntoView?.({ block: "nearest" });
  }, [open, listId, active]);

  const pick = (id: string) => {
    api.getState().switchChat(id);
    setOpen(false);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (filtered.length) setHighlight((active + (e.key === "ArrowDown" ? 1 : -1) + filtered.length) % filtered.length);
    } else if (e.key === "Enter" && filtered[active]) {
      e.preventDefault();
      pick(filtered[active].id);
    }
  };

  return (
    <Popover
      open={open}
      onClose={close}
      label="Previous chats"
      placement="below"
      align="end"
      trigger={
        <IconButton
          label="Previous chats"
          data-popover-trigger
          aria-haspopup="dialog"
          aria-expanded={open}
          onClick={() => {
            setQuery("");
            setHighlight(Math.max(0, chats.findIndex((c) => c.id === activeChatId)));
            setOpen((o) => !o);
          }}
        >
          <MessagesSquare size={17} />
        </IconButton>
      }
    >
      <div className={styles.history}>
        <TextField
          label="Search chats"
          placeholder="Search chats"
          icon={<Search size={15} />}
          className={styles.historySearch}
          autoFocus
          value={query}
          role="combobox"
          aria-expanded
          aria-controls={listId}
          aria-activedescendant={filtered[active] ? `${listId}-${active}` : undefined}
          onChange={(e) => {
            setQuery(e.target.value);
            setHighlight(0);
          }}
          onKeyDown={onKeyDown}
        />
        <OverlayScroll as="ul" id={listId} role="listbox" aria-label="Chats in this project" className={styles.historyList}>
          {filtered.length === 0 && <li className={styles.historyEmpty}>No chats match “{query}”</li>}
          {filtered.map((c, i) => {
            const hasDraft = c.draft.trim() !== "" || c.draftReferences.length > 0;
            const count = c.messages.filter((m) => m.role === "user").length;
            const messages = count === 0 ? "No messages" : count === 1 ? "1 message" : `${count} messages`;
            return (
              <li
                key={c.id}
                id={`${listId}-${i}`}
                role="option"
                aria-selected={i === active}
                aria-current={c.id === activeChatId ? "true" : undefined}
                className={styles.historyRow}
                onMouseDown={(e) => e.preventDefault()}
                onMouseEnter={() => setHighlight(i)}
                onClick={() => pick(c.id)}
              >
                <span className={styles.checkSlot}>{c.id === activeChatId && <Check size={16} aria-label="Current chat" />}</span>
                <span className={[styles.historyTitle, styles.ellipsis].join(" ")}>{c.title}</span>
                <span className={styles.historyMeta}>{!hasDraft ? messages : count === 0 ? "Draft" : `Draft, ${messages}`}</span>
              </li>
            );
          })}
        </OverlayScroll>
      </div>
    </Popover>
  );
}

export function AgentPanel() {
  const chat = useEditor(selectActiveChat);
  const connection = useEditor((s) => s.connection);
  const draftRef = useRef<HTMLTextAreaElement>(null);
  if (!chat) return <div className={styles.panel} />;
  return (
    <div className={styles.panel}>
      <ChatTitle key={`title-${chat.id}`} chatId={chat.id} title={chat.title} />
      <Thread key={`thread-${chat.id}`} messages={chat.messages} draftRef={draftRef} connection={connection} />
      <Composer key={chat.id} draftRef={draftRef} />
    </div>
  );
}

const DemoNote = () => (
  <p className={styles.banner} role="note">
    <Info size={15} aria-hidden />
    <span>Demo mode. No agent is connected, so requests aren't sent. Connect Claude Code or Codex in Settings.</span>
  </p>
);

/** An empty chat with no agent: which ones Tomada works with, and the way to connect one. */
function ConnectAgent() {
  const api = useEditorApi();
  const installed = useEditor((s) => s.connection?.installed);
  return (
    <div className={styles.start}>
      <h3 className={styles.startTitle}>Connect an agent</h3>
      <p className={styles.startText}>Tomada works with an agent on this PC, signed in with your own account. Install one of these, then connect it in Settings.</p>
      <ul className={styles.agents}>
        {(["claude", "codex"] as const).map((id) => (
          <li key={id}>
            <span>{PROVIDER_LABEL[id]}</span>
            {/* Unknown until the agent host has looked: then nothing is claimed. */}
            {installed && <span className={styles.agentState}>{installed[id] ? "Not connected" : "Not installed"}</span>}
          </li>
        ))}
      </ul>
      <Button variant="primary" onClick={() => api.getState().openSettings("providers")}>
        Open Settings
      </Button>
    </div>
  );
}

/** The same in a chat that already has messages. */
function Disconnected() {
  const api = useEditorApi();
  return (
    <div className={styles.banner} role="note">
      <CircleAlert size={15} aria-hidden />
      <span>No agent is connected. Install Claude Code or Codex, then connect it in Settings.</span>
      <Button onClick={() => api.getState().openSettings("providers")}>Open Settings</Button>
    </div>
  );
}

const SUGGESTIONS = [
  { text: "Tighten the first ten seconds", icon: Scissors },
  { text: "Find every pause longer than half a second", icon: AudioLines },
  { text: "What would you cut?", icon: MessageSquare },
];

function NewChat({ draftRef }: { draftRef: RefObject<HTMLTextAreaElement | null> }) {
  const api = useEditorApi();
  return (
    <div className={styles.start}>
      <h3 className={styles.startTitle}>What should change?</h3>
      <p className={styles.startText}>Ask for an edit, a plan or advice. Type @ to point at something in the film.</p>
      <p className={styles.startHint}>Or drag it here: a clip with Alt, a track by its icon, a range drawn on the ruler with Shift, a file from Media.</p>
      {SUGGESTIONS.map(({ text, icon: Icon }) => (
        <button
          key={text}
          type="button"
          className={styles.suggestion}
          onClick={() => {
            // Only fills the draft; nothing is sent until the user chooses to.
            api.getState().setDraft(text);
            draftRef.current?.focus();
          }}
        >
          <Icon size={16} aria-hidden />
          {text}
        </button>
      ))}
    </div>
  );
}

function ChatTitle({ chatId, title }: { chatId: string; title: string }) {
  const api = useEditorApi();
  const [menuOpen, setMenuOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const [value, setValue] = useState(title);
  const close = useCallback(() => setMenuOpen(false), []);

  const save = () => {
    const next = value.trim();
    if (next && next !== title) api.getState().renameChat(chatId, next);
    setEditing(false);
  };

  return (
    <div className={styles.titleRow}>
      {editing ? (
        <input
          className={styles.titleInput}
          aria-label="Chat name"
          value={value}
          autoFocus
          onFocus={(e) => e.currentTarget.select()}
          onChange={(e) => setValue(e.target.value)}
          onBlur={save}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              save();
            } else if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              setValue(title);
              setEditing(false);
            }
          }}
        />
      ) : (
        <h2 className={[styles.title, styles.ellipsis].join(" ")} title={title}>
          {title}
        </h2>
      )}
      <Popover
        open={menuOpen}
        onClose={close}
        label="Chat options"
        placement="below"
        align="end"
        trigger={
          <IconButton label="Chat options" data-popover-trigger aria-haspopup="menu" aria-expanded={menuOpen} onClick={() => setMenuOpen((o) => !o)}>
            <Ellipsis size={16} />
          </IconButton>
        }
      >
        <Menu label="Chat options">
          <MenuItem
            icon={<Pencil size={16} />}
            onClick={() => {
              setMenuOpen(false);
              setValue(title);
              setEditing(true);
            }}
          >
            Rename
          </MenuItem>
        </Menu>
      </Popover>
    </div>
  );
}

/** Within this many pixels of the end counts as at the end. */
const AT_END = 24;

/**
 * Where the conversation stands. A new request goes to the top at most, and its answer grows under it: text that
 * arrives never moves what is being read. "Go to the end" follows the newest text until the reader scrolls away.
 */
function useReadingPlace(messages: ChatMessage[]) {
  const viewport = useRef<HTMLDivElement>(null);
  const following = useRef(false);
  const [more, setMore] = useState(false);
  const asked = messages.findLast((m) => m.role === "user")?.id;
  const seen = useRef<string | undefined>(undefined);
  /** The answer still pushes its request up: ends once the reader scrolls. */
  const climbing = useRef(false);
  /** Where this hook last put the thread; anywhere else is the reader's doing. */
  const place = useRef(0);

  const look = useCallback(() => {
    const el = viewport.current;
    if (el) setMore(el.scrollHeight - el.clientHeight - el.scrollTop > AT_END);
  }, []);

  useLayoutEffect(() => {
    const el = viewport.current;
    if (!el || messages.length === 0) return;
    const end = el.scrollHeight - el.clientHeight;
    const opened = seen.current === undefined;
    if (asked !== seen.current) {
      seen.current = asked ?? "";
      climbing.current = true;
      following.current = false;
    }
    if (opened || following.current) el.scrollTop = end;
    else if (climbing.current) {
      const request = [...el.querySelectorAll<HTMLElement>("[data-request]")].at(-1);
      const top = request ? el.scrollTop + request.getBoundingClientRect().top - el.getBoundingClientRect().top - 14 : end;
      el.scrollTop = Math.max(el.scrollTop, Math.min(end, top));
    }
    place.current = el.scrollTop;
    look();
  }, [messages, asked, look]);

  const onScroll = () => {
    const el = viewport.current;
    if (!el) return;
    if (Math.abs(el.scrollTop - place.current) > 1) {
      climbing.current = false;
      if (el.scrollTop < place.current) following.current = false;
      place.current = el.scrollTop;
    }
    look();
  };
  const toEnd = () => {
    const el = viewport.current;
    if (!el) return;
    following.current = true;
    el.scrollTop = el.scrollHeight;
    place.current = el.scrollTop; // the browser's own end, not the height
    look();
  };
  // Opening the steps, a narrower panel: what is below changes without a message.
  useEffect(() => {
    const el = viewport.current;
    if (!el) return;
    const ro = new ResizeObserver(() => look());
    ro.observe(el);
    if (el.firstElementChild) ro.observe(el.firstElementChild);
    return () => ro.disconnect();
  }, [look, messages.length === 0]);
  return { viewport, onScroll, more, toEnd };
}

function Thread({ messages, draftRef, connection }: { messages: ChatMessage[]; draftRef: RefObject<HTMLTextAreaElement | null>; connection: AgentConnection | null }) {
  const api = useEditorApi();
  const fps = useEditor((s) => s.project?.sequence.fps ?? 30);
  const { viewport, onScroll, more, toEnd } = useReadingPlace(messages);
  const drafting = useEditor((s) => {
    const c = selectActiveChat(s);
    return !!c && (c.draft.trim() !== "" || c.draftReferences.length > 0);
  });

  if (messages.length === 0) {
    return (
      <OverlayScroll wrapperClassName={styles.threadWrap} className={styles.thread} viewportRef={viewport} data-testid="agent-thread">
        {connection?.status === "demo" && <DemoNote />}
        {connection?.status === "disconnected" ? <ConnectAgent /> : <NewChat draftRef={draftRef} />}
      </OverlayScroll>
    );
  }

  // The last request once more, as it was. Not over a draft: that is already the next request. Nor after a turn that
  // changed something, which it would do twice.
  const asked = messages.findLast((m) => m.role === "user");
  const last = messages.at(-1);
  const retry =
    asked && !drafting && (!last?.activity || changedNothing(last.activity)) && connection?.status === "connected"
      ? () => {
          const s = api.getState();
          s.setDraft(asked.text);
          for (const r of asked.references) s.addReference(r);
          void s.send();
        }
      : undefined;
  const waiting = last?.activity?.asks.some((q) => !q.answer);

  return (
    <OverlayScroll wrapperClassName={styles.threadWrap} className={styles.thread} viewportRef={viewport} onScroll={onScroll} data-scroll-end data-testid="agent-thread">
      <div className={styles.reading}>
        {connection?.status === "demo" && <DemoNote />}
        {connection?.status === "disconnected" && <Disconnected />}
        <div className={`${styles.log} selectable`} role="log" aria-label="Conversation">
          {messages.map((m) => {
            if (m.role === "user") {
              return (
                <div key={m.id} className={styles.userTurn} data-request>
                  {m.text && <div className={styles.bubble}>{m.text}</div>}
                  {m.references.length > 0 && (
                    <ul className={styles.frozenRefs} aria-label="References sent with this request">
                      {m.references.map((r) => (
                        <li key={r.id}>{describeTarget(r.target, fps)}</li>
                      ))}
                    </ul>
                  )}
                  {m.delivery === "not-sent" && (
                    <span className={styles.notSent}>
                      <CircleAlert size={14} aria-hidden />
                      Not sent
                    </span>
                  )}
                </div>
              );
            }
            const onRetry = m === last ? retry : undefined;
            if (m.role === "system") {
              return (
                <div key={m.id} className={styles.notice}>
                  <p role="status">{m.text}</p>
                  {onRetry && <Button onClick={onRetry}>Try again</Button>}
                </div>
              );
            }
            if (m.activity) return <AgentTurn key={m.id} message={{ ...m, activity: m.activity }} onRetry={onRetry} />;
            return <Answer key={m.id} text={m.text} />;
          })}
        </div>
      </div>
      {more && (
        <Button className={styles.toEnd} onClick={toEnd}>
          <ArrowDown size={15} aria-hidden />
          {waiting ? "Waiting for your answer" : "Go to the end"}
        </Button>
      )}
    </OverlayScroll>
  );
}
