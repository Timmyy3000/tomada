import { useCallback, useEffect, useId, useMemo, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { Check, CircleAlert, Ellipsis, History, Info, Plus, Search } from "lucide-react";
import { IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import type { ChatMessage } from "../../domain/types";
import { PROVIDER_LABEL, providerOf, selectActiveChat, useEditor, useEditorApi } from "../../state/store";
import { AgentTurn } from "./AgentTurn";
import { Composer } from "./Composer";
import { describeTarget } from "./references";
import { focusMenu, onMenuKeyDown } from "./shared";
import styles from "./AgentPanel.module.css";
import { OverlayScroll } from "../../components/OverlayScroll";

/** New chat and Previous chats, rendered by the shell in the dock header. */
export function AgentHeaderActions() {
  const api = useEditorApi();
  return (
    <>
      <IconButton label="New chat" onClick={() => api.getState().newChat()}>
        <Plus size={16} />
      </IconButton>
      <ChatHistory />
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
          <History size={16} />
        </IconButton>
      }
    >
      <div className={styles.history}>
        <label className={styles.historySearch}>
          <Search size={16} aria-hidden />
          <input
            autoFocus
            type="search"
            placeholder="Search chats"
            aria-label="Search chats"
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
        </label>
        <OverlayScroll as="ul" id={listId} role="listbox" aria-label="Chats in this project" className={styles.historyList}>
          {filtered.length === 0 && <li className={styles.historyEmpty}>No chats match “{query}”</li>}
          {filtered.map((c, i) => {
            const hasDraft = c.draft.trim() !== "" || c.draftReferences.length > 0;
            const count = c.messages.filter((m) => m.role === "user").length;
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
                <span className={styles.checkSlot}>{c.id === activeChatId && <Check size={14} aria-label="Current chat" />}</span>
                <span className={[styles.historyTitle, styles.ellipsis].join(" ")}>{c.title}</span>
                <span className={styles.historyMeta}>
                  {hasDraft && <span className={styles.draftTag}>Draft</span>}
                  {count === 0 ? "No messages" : count === 1 ? "1 message" : `${count} messages`}
                </span>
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
      <Thread messages={chat.messages} draftRef={draftRef} lead={<ConnectionBanner status={connection?.status} />} />
      <SignInBanner />
      <Composer key={chat.id} draftRef={draftRef} />
    </div>
  );
}

/** Connection notice at the top of the thread: it scrolls with the thread, which keeps the title and composer fixed. */
function ConnectionBanner({ status }: { status: string | undefined }) {
  return (
    <>
      {status === "demo" && (
        <p className={styles.banner} role="note">
          <Info size={14} aria-hidden />
          <span>Demo mode. No agent is connected, so requests aren't sent. Connect Claude or Codex in Settings.</span>
        </p>
      )}
      {status === "disconnected" && (
        <p className={styles.banner} role="note">
          <CircleAlert size={14} aria-hidden />
          <span>No agent is connected. Install Claude or Codex, then connect it in Settings.</span>
        </p>
      )}
    </>
  );
}

/** The chosen model's provider rejected its sign-in: its requests are paused, and the draft waits (24C). */
function SignInBanner() {
  const provider = useEditor((s) => providerOf(s.modelId));
  const expired = useEditor((s) => (provider ? s.agentProviders[provider].expired : false));
  const signInAgain = useEditor((s) => s.signInAgain);
  if (!provider || !expired) return null;
  return (
    <p className={`${styles.banner} ${styles.paused}`} role="status">
      <CircleAlert size={14} aria-hidden />
      <span>
        {PROVIDER_LABEL[provider]}'s sign-in expired. {PROVIDER_LABEL[provider]} requests are paused.{" "}
        <button type="button" className={styles.bannerAction} onClick={() => void signInAgain(provider)}>
          Sign in again
        </button>
      </span>
    </p>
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
        <div role="menu" aria-label="Chat options" className={styles.optionsMenu} ref={focusMenu} onKeyDown={onMenuKeyDown}>
          <button
            type="button"
            role="menuitem"
            className={styles.menuRow}
            onClick={() => {
              setMenuOpen(false);
              setValue(title);
              setEditing(true);
            }}
          >
            <span className={styles.menuName}>Rename</span>
          </button>
        </div>
      </Popover>
    </div>
  );
}

const SUGGESTIONS = ["Plan a walkthrough", "Tighten the product intro", "Cut the pause in @0:11-0:14"];

function Thread({ messages, draftRef, lead }: { messages: ChatMessage[]; draftRef: RefObject<HTMLTextAreaElement | null>; lead: ReactNode }) {
  const api = useEditorApi();
  const fps = useEditor((s) => s.project?.sequence.fps ?? 30);
  const scrollRef = useRef<HTMLDivElement>(null);

  // Keep the newest message in view. An empty chat stays at the top, where the connection notice is.
  useEffect(() => {
    const el = scrollRef.current;
    if (el && messages.length > 0) el.scrollTop = el.scrollHeight;
  }, [messages.length, messages.at(-1)?.text.length, messages.at(-1)?.activity]);

  if (messages.length === 0) {
    return (
      <OverlayScroll wrapperClassName={styles.threadWrap} className={styles.thread} viewportRef={scrollRef} data-testid="agent-thread">
        {lead}
        <div className={styles.empty}>
          <p className={styles.emptyLead}>Ask for an edit, a plan or advice about this cut.</p>
          <p className={styles.emptyHint}>Type @ to point at a clip, track or range, or drag one here: Alt-drag a clip, drag a track icon, or Shift-drag the ruler and drag the range.</p>
          <div className={styles.emptySuggestions}>
            {SUGGESTIONS.map((text) => (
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
                {text}
              </button>
            ))}
          </div>
        </div>
      </OverlayScroll>
    );
  }

  return (
    <OverlayScroll wrapperClassName={styles.threadWrap} className={styles.thread} viewportRef={scrollRef} data-scroll-end data-testid="agent-thread">
      {lead}
      <div className={`${styles.log} selectable`} role="log" aria-label="Conversation">
      {messages.map((m) => {
        if (m.role === "user") {
          return (
            <div key={m.id} className={styles.userTurn}>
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
                  <CircleAlert size={12} aria-hidden />
                  Not sent
                </span>
              )}
            </div>
          );
        }
        if (m.role === "system") {
          return (
            <p key={m.id} className={styles.notice} role="status">
              {m.text}
            </p>
          );
        }
        if (m.activity) return <AgentTurn key={m.id} message={{ ...m, activity: m.activity }} />;
        return (
          <div key={m.id} className={styles.agentTurn}>
            {m.text}
          </div>
        );
      })}
      </div>
    </OverlayScroll>
  );
}
