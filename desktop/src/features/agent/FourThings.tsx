import { useEffect, useState } from "react";
import { ArrowUp, ChevronDown, ChevronRight, Circle, CircleCheck } from "lucide-react";
import film from "../../../sample/film.json";
import { Button } from "../../components/Button";
import { agentWorking } from "../../domain/agent";
import type { Chat, Project } from "../../domain/types";
import { selectActiveChat, useEditor, useEditorApi } from "../../state/store";
import { openChatSetup } from "../chat-setup/store";
import { isPictureTrack } from "../timeline/editMath";
import styles from "./FourThings.module.css";

/** The sample film, wherever its copy lies and whatever it is called now: by the file of its first scene. */
export const isSample = (p: Project | null): boolean => !!p?.media.some((m) => m.id === film.first);

const BY_HAND = "Drag the end of the first clip to make it shorter";
/** Each works on this film without the speech model: its words came with it (sample/make/film.py tries them so). */
export const SENTENCES = ["Cut the pauses and the ums", "Add captions", "Make the title bigger and red"];

const KEY = "tomada.sample";
const kept = (): string[] => {
  try {
    const list: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(list) ? list.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
};

/** Its first scene is one clip still, and ends sooner than it did: in seconds, for the film can be given other pictures a second. */
const trimmed = (p: Project) => {
  const pictures = new Set(p.sequence.tracks.filter(isPictureTrack).map((t) => t.id));
  const own = p.sequence.clips.filter((c) => c.assetId === film.first && pictures.has(c.trackId));
  return own.length === 1 && own[0]!.duration / p.sequence.fps < film.frames / 30 - 0.02;
};

/** At the top of the sample film's chat: one thing to do by hand, and three sentences to click. */
export function FourThings() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project)!;
  const connected = useEditor((s) => s.connection?.status === "connected");
  // Not before it is known: the programs take a moment to answer.
  const missing = useEditor((s) => s.connection?.status === "disconnected");
  const chats = useEditor((s) => s.chats);
  const working = useEditor((s) => agentWorking(selectActiveChat(s)?.messages ?? []));
  const talking = useEditor((s) => (selectActiveChat(s)?.messages.length ?? 0) > 0);
  const [done, setDone] = useState(kept);
  const [open, setOpen] = useState(true);

  // Done stays done, though it is undone in the film or another chat is opened.
  useEffect(() => {
    const now = new Set(done);
    if (trimmed(project)) now.add(BY_HAND);
    for (const { messages } of chats) {
      // The chat may ask first: what it does once that is answered is still this sentence's.
      let asked: string | null = null;
      for (const m of messages) {
        if (m.role === "user" && SENTENCES.includes(m.text)) asked = m.text;
        if (asked && (m.activity?.edits ?? 0) > 0) now.add(asked);
        // Nothing came of it: what is done next is something else's.
        if (m.delivery === "not-sent" || m.activity?.status === "failed" || m.activity?.status === "stopped") asked = null;
      }
    }
    if (now.size === done.length) return;
    setDone([...now]);
    try {
      localStorage.setItem(KEY, JSON.stringify([...now]));
    } catch {
      // Storage refused: known for this run.
    }
  }, [project, chats, done]);

  const ask = (text: string) => {
    const chat = selectActiveChat(api.getState());
    if (!chat || working) return;
    // What is being written stays for the next request, and what it points at.
    const put = (draft: string, draftReferences: Chat["draftReferences"]) => api.setState((s) => ({ chats: s.chats.map((c) => (c.id === chat.id ? { ...c, draft, draftReferences } : c)) }));
    put(text, []);
    void api.getState().send();
    put(chat.draft, chat.draftReferences);
  };
  const Arrow = open ? ChevronDown : ChevronRight;
  return (
    <section className={styles.four} aria-labelledby="four-things" data-small={talking || undefined}>
      <h3 id="four-things" className={styles.head}>
        <button type="button" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          Four things to try
          {done.length > 0 && <span className={styles.count}>{done.length === 4 ? "All done" : `${done.length} done`}</span>}
          <Arrow size={15} aria-hidden />
        </button>
      </h3>
      {open && (
        <>
          {!talking && <p>{missing ? "The first works right away. The sentences need the chat." : "Do the first by hand. Click a sentence and the chat does it."}</p>}
          <ul>
            <li data-done={done.includes(BY_HAND) || undefined}>
              <span className={styles.thing}>
                <Mark done={done.includes(BY_HAND)} />
                <span>
                  {BY_HAND}
                  {!done.includes(BY_HAND) && !talking && <small>On the timeline</small>}
                </span>
              </span>
            </li>
            {SENTENCES.map((t) => (
              <li key={t} data-done={done.includes(t) || undefined}>
                <button type="button" className={styles.thing} disabled={!connected} aria-disabled={working || undefined} onClick={() => ask(t)}>
                  <Mark done={done.includes(t)} />
                  <span>“{t}”</span>
                  <ArrowUp size={15} className={styles.send} aria-hidden />
                </button>
              </li>
            ))}
          </ul>
          {missing && (
            <Button variant="primary" onClick={() => openChatSetup()}>
              Set up the chat
            </Button>
          )}
        </>
      )}
    </section>
  );
}

const Mark = ({ done }: { done: boolean }) => (done ? <CircleCheck size={20} strokeWidth={1.6} className={styles.done} aria-label="Done" /> : <Circle size={20} strokeWidth={1.5} className={styles.open} aria-hidden />);
