import { useCallback, useEffect, useRef, useState } from "react";
import { useEditorApi } from "../../state/store";
import styles from "./PropertiesPanel.module.css";

/** What was typed, read: a value to save, why it can't be, or null when there is nothing to save. */
export type Read<T> = { value: T } | { why: string } | null;

interface Draft {
  text: string;
  why?: string;
}

/**
 * What is typed in a field until it is saved. It belongs to what the field was drawn for: give the field a `key` of
 * that, and typed text is saved there when the field goes away, whatever took it away (another selection, an agent's
 * edit, another panel). Text that can't be saved stays in the field with the reason; when the field has gone, the
 * status says both. `save` says why it couldn't, or null.
 */
export function useDraft<T>(read: (text: string) => Read<T>, save: (value: T) => Promise<string | null>, saved?: () => void) {
  const api = useEditorApi();
  const [draft, setDraft] = useState<Draft | null>(null);
  const live = useRef({ draft, read, save, here: true, saving: null as string | null, saved });
  Object.assign(live.current, { draft, read, save, saved });

  const commit = useCallback(async () => {
    const now = live.current;
    const text = now.draft?.text;
    if (text === undefined || now.saving === text) return;
    const refused = (why: string) => {
      if (now.here) setDraft((d) => (d && d.text !== text ? d : { text, why }));
      else api.getState().notify(`“${text}” wasn't saved. ${why}`, true);
    };
    const got = now.read(text);
    if (!got) return setDraft(null);
    if ("why" in got) return refused(got.why);
    now.saving = text;
    const why = await now.save(got.value);
    now.saving = null;
    if (why) return refused(why);
    // At once, or a field that goes away right after would save it a second time.
    if (now.draft?.text === text) now.draft = null;
    if (now.here) {
      setDraft((d) => (d?.text === text ? null : d));
      now.saved?.();
    }
  }, [api]);

  useEffect(() => {
    const now = live.current;
    now.here = true;
    return () => {
      now.here = false;
      void commit();
    };
  }, [commit]);

  return {
    text: draft?.text,
    why: draft?.why,
    type: (text: string) => setDraft({ text }),
    /** At once: a field dropped as it goes away has nothing to save. */
    drop: () => {
      live.current.draft = null;
      setDraft(null);
    },
    commit: () => void commit(),
  };
}

/** Why what is in the field isn't saved, under it. */
export const FieldWhy = ({ why }: { why: string | undefined }) =>
  why ? (
    <span role="alert" className={styles.fieldWhy}>
      {why}
    </span>
  ) : null;
