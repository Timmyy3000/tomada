import { Fragment, useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { ArrowDown, AudioLines, Check, CircleAlert, Ellipsis, Info, LoaderCircle, MessageSquare, MessagesSquare, Pencil, Plus, Scissors, Search } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { PROVIDER_LABEL } from "../../adapter/agent";
import type { AgentConnection, Chat, ChatMessage } from "../../domain/types";
import { providerOf, selectActiveChat, useEditor, useEditorApi } from "../../state/store";
import { openChatSetup } from "../chat-setup/store";
import { AgentTurn, changedNothing } from "./AgentTurn";
import { Answer } from "./Answer";
import { Composer } from "./Composer";
import { readable } from "./markdown";
import { describeTarget } from "./references";
import { Menu, MenuItem, menuSurface } from "../../components/Menu";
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

const dayOf = (c: Chat) => (new Date(c.createdAt).toDateString() === new Date().toDateString() ? "Today" : "Earlier");

function ChatHistory() {
  const api = useEditorApi();
  const chats = useEditor((s) => s.chats);
  const activeChatId = useEditor((s) => s.activeChatId);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState(0);
  const close = useCallback(() => setOpen(false), []);
  const listId = useId();
  // The open chat's own menu, from its "…" or the menu key: how far down it stands. Then its name as a field.
  const box = useRef<HTMLDivElement>(null);
  const [menuAt, setMenuAt] = useState<number | null>(null);
  const [naming, setNaming] = useState(false);
  const openMenu = (row: HTMLElement | null) => {
    if (row && box.current) setMenuAt(row.getBoundingClientRect().bottom - box.current.getBoundingClientRect().top);
  };
  const search = () => box.current?.querySelector<HTMLElement>('[role="combobox"]')?.focus();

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
    } else if ((e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) && filtered[active]?.id === activeChatId) {
      e.preventDefault();
      openMenu(document.getElementById(`${listId}-${active}`));
    }
  };

  return (
    <Popover
      open={open}
      onClose={close}
      label="Previous chats"
      placement="below"
      align="end"
      offset={100} // from its button to the end of the row
      trigger={
        <IconButton
          label="Previous chats"
          data-popover-trigger
          aria-haspopup="dialog"
          aria-expanded={open}
          onClick={() => {
            setQuery("");
            setHighlight(Math.max(0, chats.findIndex((c) => c.id === activeChatId)));
            setMenuAt(null);
            setNaming(false);
            setOpen((o) => !o);
          }}
        >
          <MessagesSquare size={17} />
        </IconButton>
      }
    >
      <div className={styles.history} ref={box} onPointerDown={() => setMenuAt(null)}>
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
              <Fragment key={c.id}>
                {dayOf(c) !== (i > 0 ? dayOf(filtered[i - 1]!) : null) && (
                  <li role="presentation" className={styles.historyHeading}>
                    {dayOf(c)}
                  </li>
                )}
                <li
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
                  {naming && c.id === activeChatId ? (
                    <ChatName
                      title={c.title}
                      onDone={(title) => {
                        if (title) api.getState().renameChat(c.id, title);
                        setNaming(false);
                        search();
                      }}
                    />
                  ) : (
                    <span className={[styles.historyTitle, styles.ellipsis].join(" ")}>{c.title}</span>
                  )}
                  <span className={styles.historyMeta}>{!hasDraft ? messages : count === 0 ? "Draft" : `Draft, ${messages}`}</span>
                  {c.id === activeChatId && !naming && (
                    <IconButton
                      label="Chat options"
                      className={styles.historyMenu}
                      aria-haspopup="menu"
                      aria-expanded={menuAt !== null}
                      tabIndex={-1} // the menu key opens it from the search field
                      onPointerDown={(e) => e.stopPropagation()}
                      onClick={(e) => {
                        e.stopPropagation();
                        if (menuAt === null) openMenu(e.currentTarget.closest("li"));
                        else setMenuAt(null);
                      }}
                    >
                      <Ellipsis size={16} />
                    </IconButton>
                  )}
                </li>
              </Fragment>
            );
          })}
        </OverlayScroll>
        {menuAt !== null && (
          <div className={`${menuSurface} ${styles.chatMenu}`} style={{ top: menuAt }} onPointerDown={(e) => e.stopPropagation()}>
            <Menu label="Chat options">
              <MenuItem
                icon={<Pencil size={16} />}
                onClick={() => {
                  setMenuAt(null);
                  setNaming(true);
                }}
              >
                Rename
              </MenuItem>
            </Menu>
          </div>
        )}
      </div>
    </Popover>
  );
}

/** The chat's name while it is being changed: Enter or going anywhere else saves, Escape leaves it as it was. */
function ChatName({ title, onDone }: { title: string; onDone: (title: string | null) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  const end = (save: boolean) => {
    if (done.current) return;
    done.current = true;
    onDone((save && input.current?.value.trim()) || null);
  };
  const latest = useRef(end);
  latest.current = end;
  // Before the popover hears it: Escape and a press outside close that, and would take the name's field along.
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      latest.current(false);
    };
    const onDown = (e: PointerEvent) => {
      if (e.target !== input.current) latest.current(true);
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("pointerdown", onDown, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerdown", onDown, true);
    };
  }, []);
  return (
    <input
      ref={input}
      className={styles.nameInput}
      aria-label="Chat name"
      defaultValue={title}
      autoFocus
      onFocus={(e) => e.currentTarget.select()}
      onMouseDown={(e) => e.stopPropagation()}
      onClick={(e) => e.stopPropagation()}
      onBlur={() => end(true)}
      onKeyDown={(e) => {
        if (e.key !== "Enter") return;
        e.preventDefault();
        end(true);
      }}
    />
  );
}

export function AgentPanel() {
  const chat = useEditor(selectActiveChat);
  const connection = useEditor((s) => s.connection);
  const draftRef = useRef<HTMLTextAreaElement>(null);
  if (!chat) return <div className={styles.panel} />;
  return (
    <div className={styles.panel}>
      <Thread key={`thread-${chat.id}`} messages={chat.messages} draftRef={draftRef} connection={connection} />
      <Running chat={chat} />
      <Composer key={chat.id} draftRef={draftRef} />
    </div>
  );
}

/** What the agent left running, each to be ended: a request's own Stop is gone by then. */
function Running({ chat }: { chat: Chat }) {
  const api = useEditorApi();
  if (!chat.running?.length) return null;
  return (
    <ul className={styles.running} aria-label="Still running">
      {chat.running.map((t) => (
        <li key={t.id}>
          <LoaderCircle size={14} className={styles.spin} aria-hidden />
          Still running
          <span className={styles.stepWhat} title={readable(t.what)}>
            {readable(t.what)}
          </span>
          <Button variant="quiet" aria-label={`Stop ${readable(t.what)}`} onClick={() => api.getState().endForAgent(t.id)}>
            Stop
          </Button>
        </li>
      ))}
    </ul>
  );
}

const DemoNote = () => (
  <p className={styles.banner} role="note">
    <Info size={15} aria-hidden />
    <span>Demo mode. The chat isn’t set up, so requests aren’t sent.</span>
  </p>
);

/** An empty chat that isn't set up: what it's for, and the way to it. */
const SetUp = () => (
  <div className={styles.start}>
    <h3 className={styles.startTitle}>Say it, and it’s cut</h3>
    <p className={styles.startText}>Write what to change in your own words. The chat does it on the timeline, and Undo takes it back.</p>
    <ul className={styles.says} aria-label="For example">
      <li>Cut every pause longer than a second</li>
      <li>Add captions to the first minute</li>
    </ul>
    <Button variant="primary" onClick={() => openChatSetup()}>
      Set up the chat
    </Button>
    <p className={styles.needs}>You need a Claude or ChatGPT account, usually a paid one.</p>
  </div>
);

/** The same in a chat that already has messages. */
const Disconnected = () => (
  <div className={styles.banner} role="note">
    <CircleAlert size={15} aria-hidden />
    <span>The chat isn’t set up. It needs Claude or Codex.</span>
    <Button onClick={() => openChatSetup()}>Set up the chat</Button>
  </div>
);

/** Said before a request is sent for nothing. */
function SignedOut() {
  const api = useEditorApi();
  const who = useEditor((s) => (s.connection?.status === "connected" ? providerOf(s.modelId) : null));
  const out = useEditor((s) => !!who && s.agentProviders[who].signedOut);
  // Signed in, in another window: heard on coming back.
  useEffect(() => {
    if (!out || !who) return;
    const look = () => void api.getState().lookAt(who);
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, [api, out, who]);
  if (!out || !who) return null;
  return (
    <div className={styles.banner} role="note">
      <CircleAlert size={15} aria-hidden />
      <span>{PROVIDER_LABEL[who]} isn’t signed in.</span>
      <Button aria-label={`Sign in to ${PROVIDER_LABEL[who]}`} onClick={() => openChatSetup({ provider: who })}>
        Sign in
      </Button>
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
        {connection?.status === "disconnected" ? <SetUp /> : <NewChat draftRef={draftRef} />}
        <SignedOut />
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
  const refused = last?.activity?.refused;
  const signIn = refused ? () => openChatSetup({ provider: refused.by, refused: refused.why }) : undefined;

  return (
    <OverlayScroll wrapperClassName={styles.threadWrap} className={styles.thread} viewportRef={viewport} onScroll={onScroll} data-scroll-end data-testid="agent-thread">
      <div className={styles.reading}>
        {connection?.status === "demo" && <DemoNote />}
        {connection?.status === "disconnected" && <Disconnected />}
        {!last?.activity?.refused && <SignedOut />}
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
            if (m.activity) return <AgentTurn key={m.id} message={{ ...m, activity: m.activity }} onRetry={onRetry} onSignIn={m === last ? signIn : undefined} />;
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
