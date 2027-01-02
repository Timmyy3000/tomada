import { useEffect, useState } from "react";
import { Button } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import type { MediaAsset } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./AllowMedia.module.css";

/** How long between two looks for a file whose disk hasn't answered. */
const LOOK_AGAIN_MS = 2000;

type Asking = MediaAsset & { asks: NonNullable<MediaAsset["asks"]> };

/** "\\server\share\x.mp4" → "server"; a mapped drive has only its letter. */
const computerOf = (path: string) => /^[\\/]{2}([^\\/]+)/.exec(path)?.[1] ?? `drive ${path.slice(0, 2)}`;

/**
 * "Allow these files?": media the open project lists outside its own folder, before anything looks at it. The project
 * file says where that media is, and the project can be a stranger's. Asked once for each file; a file left out can be
 * allowed later in Media.
 */
export function AllowMedia() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project);
  // Allowed files on a disk that is slow to answer: look again by itself until it has.
  const media = project?.media;
  useEffect(() => {
    if (!media?.some((m) => m.looking)) return;
    let live = true;
    const again = () =>
      setTimeout(async () => {
        if (live) await api.getState().lookAgain();
        if (live) timer = again();
      }, LOOK_AGAIN_MS);
    let timer = again();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [api, media]);
  const asking = (project?.media ?? []).filter((m): m is Asking => !!m.asks && !m.asks.refused);
  return project && asking.length ? <Question key={project.id} name={project.name} files={asking} /> : null;
}

function Question({ name, files }: { name: string; files: Asking[] }) {
  const api = useEditorApi();
  return <AllowFiles name={name} files={files.map((f) => f.asks)} onAnswer={async (allow) => void (await api.getState().answerOutsideMedia(files.map((f) => f.id), allow))} />;
}

/** The question itself, of files that `name` plays outside its own folder. */
export function AllowFiles({ name, files, onAnswer }: { name: string; files: readonly { path: string; network: boolean }[]; onAnswer: (allow: boolean) => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const network = files.filter((f) => f.network);
  const local = files.filter((f) => !f.network);
  const computers = [...new Set(network.map((f) => computerOf(f.path)))];
  const answer = async (allow: boolean) => {
    setBusy(true);
    await onAnswer(allow);
    setBusy(false);
  };

  const list = (of: typeof files) => (
    <ul className={styles.list}>
      {of.map((f) => (
        <li key={f.path} className="selectable">
          {f.path}
        </li>
      ))}
    </ul>
  );
  return (
    <DialogFrame
      title="Allow these files?"
      width={520}
      outsideCloses={false}
      onClose={() => !busy && void answer(false)}
      actions={
        <>
          {/* Focus starts on the answer that gives nothing away: Enter pressed for something else must not allow anything. */}
          <Button disabled={busy} data-first onClick={() => void answer(false)}>
            Don’t allow
          </Button>
          <Button variant="primary" disabled={busy} onClick={() => void answer(true)}>
            {files.length === 1 ? "Allow file" : `Allow ${files.length} files`}
          </Button>
        </>
      }
    >
      <p className={styles.text}>
        {name} uses {files.length === 1 ? "a file" : `${files.length} files`} outside its own folder. Tomada hasn’t opened {files.length === 1 ? "it" : "them"}. Allow {files.length === 1 ? "it" : "them"} if you trust where this project came from.
      </p>
      <div className={styles.files} tabIndex={0} role="group" aria-label="Files">
        {network.length > 0 && (
          <>
            <p className={styles.network}>
              <strong>On the network.</strong> Opening {network.length === 1 ? "this" : "these"} contacts {computers.length === 1 ? "another computer" : "other computers"}: {computers.join(", ")}
            </p>
            {list(network)}
          </>
        )}
        {local.length > 0 && (
          <>
            {network.length > 0 && <p className={styles.group}>On this computer</p>}
            {list(local)}
          </>
        )}
      </div>
    </DialogFrame>
  );
}
