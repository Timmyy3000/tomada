import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Folder } from "lucide-react";
import type { FolderProblem } from "../../adapter/client";
import { Button } from "../../components/Button";
import { useEditorApi } from "../../state/store";
import styles from "./ProjectSettingsDialog.module.css";

/** How long after a letter is typed the folder is asked about the name (ms). */
const ASK_MS = 150;

const WHY: Record<FolderProblem, (name: string) => string> = {
  taken: (name) => `“${name}” is in this folder already. Choose another name or another folder.`,
  unwritable: () => "Tomada can’t save in this folder. Choose another one.",
  gone: () => "This folder isn’t there any more. Choose another one.",
};

/**
 * Where a new project is saved: the folder for new projects, or one chosen for this project alone. What is wrong with
 * it is said before the project is made. `on`: false where there is none to make.
 */
export function useSaveIn(typed: string, on: boolean) {
  const { client } = useEditorApi().getState();
  const [usual] = useState(client.defaultFolder);
  const [folder, setFolder] = useState(usual);
  const [always, setAlways] = useState(false);
  /** The picker refused what was chosen: its own words. */
  const [refused, setRefused] = useState<string | null>(null);
  const [found, setFound] = useState<{ of: string; why: FolderProblem | null } | null>(null);
  const [first] = useState(typed);
  const [tried, setTried] = useState(false);
  const button = useRef<HTMLDivElement>(null);
  const picking = useRef(false);
  const whyId = useId();
  const name = typed.trim();
  const of = `${folder}\n${name}`;
  const chosen = folder !== usual;

  // One that can't be asked about holds nothing up: making the project says what is wrong.
  const ask = useCallback(async () => (on && (await client.folderProblem?.(folder, name).catch(() => null))) || null, [client, on, folder, name]);
  useEffect(() => {
    let over = false;
    const timer = setTimeout(() => void ask().then((why) => over || setFound({ of, why })), ASK_MS);
    return () => {
      over = true;
      clearTimeout(timer);
    };
  }, [ask, of]);

  const why = found?.of === of ? found.why : null;
  // The name a new project starts with is nobody's choice yet: that it is taken is said once it is.
  const said = why && (why !== "taken" || tried || chosen || name !== first) ? WHY[why](name) : null;
  const problem = refused ?? said;

  const choose = async () => {
    if (picking.current) return;
    picking.current = true;
    setRefused(null);
    try {
      const picked = await client.pickProjectFolder!();
      if (picked !== null && picked !== folder) {
        setFolder(picked);
        setAlways(false);
      }
    } catch (e) {
      setRefused((e as Error).message);
    } finally {
      picking.current = false;
    }
  };

  /** Asked once more as the project is made: a drive can be gone, or another project there, since. */
  const ready = async () => {
    const now = await ask();
    setFound({ of, why: now });
    setTried(true);
    setRefused(null);
    if (now) button.current?.querySelector("button")?.focus();
    return !now;
  };

  const field = (
    <>
      <div ref={button} className={styles.line} role="group" aria-label="Save in">
        <div className={styles.folder} data-bad={problem ? true : undefined} title={folder}>
          <Folder size={16} aria-hidden />
          <span>{folder.split(/[\\/]/).filter(Boolean).pop()}</span>
        </div>
        {client.pickProjectFolder && (
          <Button className={styles.choose} aria-describedby={whyId} onClick={() => void choose()}>
            Choose folder…
          </Button>
        )}
      </div>
      {problem ? (
        <p id={whyId} className={styles.error} role="alert">
          {problem}
        </p>
      ) : (
        <p id={whyId} className={`${styles.helper} ${styles.path}`}>
          {folder}
        </p>
      )}
      {!problem && chosen && (
        <label className={styles.always}>
          <input type="checkbox" checked={always} onChange={(e) => setAlways(e.currentTarget.checked)} />
          Use this folder for new projects too
        </label>
      )}
    </>
  );

  return { folder, chosen, field, ready, keep: async () => (always && chosen ? client.useForNewProjects?.(folder).catch(() => {}) : undefined) };
}
