import { useCallback, useEffect, useRef, useState } from "react";
import { useEditorApi } from "../state/store";
import styles from "./Field.module.css";

/** What was typed, read: a value to save, why it can't be, or null when there is nothing to save. */
export type Read<T> = { value: T } | { why: string } | null;

/** What there was when the first letter was typed: a value typed for a frame stays that frame's, wherever the playhead goes since. */
export interface Began<V> {
  frame: number;
  project: string | undefined;
  /** What the field showed. */
  shown: V;
}
interface Draft<V> {
  text: string;
  why?: string;
  began: Began<V>;
}

/**
 * What is typed in a field until it is saved. It belongs to what the field was drawn for: give the field a `key` of
 * that, and typed text is saved there when the field goes away, whatever took it away (another selection, an agent's
 * edit, another panel, the app closing). It belongs to its project and its frame too. Text that can't be saved stays in
 * the field with the reason; when the field has gone, the status says both. `save` says why it couldn't, or null.
 * `done` is called once there is nothing left to save.
 */
export function useDraft<T, V>(shown: V, read: (text: string, shown: V) => Read<T>, save: (value: T, began: Began<V>) => Promise<string | null>, done?: () => void) {
  const api = useEditorApi();
  const [draft, setDraft] = useState<Draft<V> | null>(null);
  const live = useRef({ draft, read, save, done, here: true, saving: null as string | null });
  Object.assign(live.current, { read, save, done });
  /** At once, not with the next drawing: the field can go away before that. */
  const put = useCallback((d: Draft<V> | null) => {
    live.current.draft = d;
    if (live.current.here) setDraft(d);
  }, []);

  const commit = useCallback(async () => {
    const now = live.current;
    const d = now.draft;
    if (!d || now.saving === d.text) return;
    const { text, began } = d;
    const refused = (why: string) => {
      if (now.draft?.text !== text) return;
      put({ ...d, why });
      if (!now.here) api.getState().notify(`“${text}” wasn’t saved. ${why}`, true);
    };
    const got = now.read(text, began.shown);
    if (got && "why" in got) return refused(got.why);
    if (got) {
      now.saving = text;
      const why = await now.save(got.value, began);
      now.saving = null;
      if (why) return refused(why);
    }
    if (now.draft?.text !== text) return;
    put(null);
    if (now.here) now.done?.();
  }, [api, put]);

  useEffect(() => {
    const now = live.current;
    now.here = true;
    const release = api.getState().holdDraft(commit, () => now.draft?.text ?? null, () => put(null));
    return () => {
      now.here = false;
      // Strict mode (tests, development) takes a new field away and puts it back at once, maybe with a first letter in it:
      // only one that is still gone after that has gone. Until then settle() knows of it.
      queueMicrotask(() => {
        if (!now.here) void commit();
        release();
      });
    };
  }, [api, commit, put]);

  return {
    text: draft?.text,
    why: draft?.why,
    type: (text: string) => put({ text, began: live.current.draft?.began ?? { frame: api.getState().frame, project: api.getState().project?.id, shown } }),
    drop: () => put(null),
    commit: () => void commit(),
  };
}

/** Whether a key is the person's own, not one the input method takes while it puts a character together. */
export const isTheirs = (e: { nativeEvent: { isComposing: boolean } }) => !e.nativeEvent.isComposing;

/** Why what is in the field isn't saved, under it: in a row of controls it takes the next line. */
export const FieldWhy = ({ why }: { why: string | undefined }) =>
  why ? (
    <span role="alert" className={styles.why}>
      {why}
    </span>
  ) : null;
