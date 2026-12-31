import { useEffect, useRef, useState } from "react";
import { FolderOpen } from "lucide-react";
import type { ProjectFit } from "../../adapter/client";
import { Button } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { newSceneAt, wholeFilm } from "../../domain/scenes";
import { formatCompact } from "../../domain/time";
import { filmOf } from "../../domain/versions";
import { plainError } from "../../adapter/engine/errors";
import { useEditor, useEditorApi } from "../../state/store";
import css from "./Scenes.module.css";

/** One that can be chosen: a recent project, or one found by Browse. */
interface Choice {
  file: string;
  name: string;
  picture?: string | undefined;
}
type Fits = ProjectFit | "asking" | { failed: string };
const nameOf = (path: string) => path.replace(/^.*[\\/]/, "").replace(/\.toma$/i, "");
const ready = (f: Fits | undefined): f is ProjectFit => typeof f === "object" && !("failed" in f);

/** Mounted with the editor; shows while the store says so. */
export function SceneImportHost() {
  const open = useEditor((s) => s.sceneImport);
  return open ? <SceneImport /> : null;
}

/**
 * Bring another project in as a scene. Each is asked about before it can be chosen: one of another size or rate stays in
 * the list and says why it can't come. The project itself isn't touched.
 */
function SceneImport() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project)!;
  const client = useEditor((s) => s.client);
  const recents = useEditor((s) => s.recents);
  const [found, setFound] = useState<Choice[]>([]);
  const [fits, setFits] = useState<ReadonlyMap<string, Fits>>(new Map());
  const [chosen, setChosen] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [why, setWhy] = useState<string | null>(null);
  const asked = useRef(new Set<string>());
  const close = () => !busy && api.setState({ sceneImport: false });

  useEffect(() => void api.getState().loadHome(), [api]);
  const mine = filmOf(project.id);
  const all: Choice[] = [...found, ...recents.filter((r) => !r.missing && r.id !== mine && r.path !== project.path && !found.some((f) => f.file === r.path)).map((r) => ({ file: r.path, name: r.name, picture: r.thumbnailUrl }))];

  // One after the other: each is read from its file.
  const files = all.map((c) => c.file).join("\n");
  useEffect(() => {
    let gone = false;
    void (async () => {
      for (const file of files.split("\n").filter(Boolean)) {
        if (gone) return;
        if (asked.current.has(file)) continue;
        asked.current.add(file);
        const say = (f: Fits) => setFits((m) => new Map(m).set(file, f));
        say("asking");
        await client.projectFits!(mine, file).then(say, (e: unknown) => say({ failed: plainError(e).text }));
      }
    })();
    return () => void (gone = true);
  }, [files, client, mine]);

  const at = newSceneAt(wholeFilm(project), api.getState().frame);
  const browse = async () => {
    const path = await client.pickProjectPath?.();
    if (!path) return;
    if (!all.some((c) => c.file === path)) setFound((f) => [{ file: path, name: nameOf(path) }, ...f]);
    setChosen(path);
  };
  const fit = chosen === null ? undefined : fits.get(chosen);
  const can = ready(fit) && fit.why === null;
  const bring = async () => {
    const choice = all.find((c) => c.file === chosen);
    if (!choice || !can || busy) return;
    setBusy(true);
    setWhy(null);
    const no = await api.getState().importScene(choice.file, choice.name, fit);
    setBusy(false);
    if (no === null) api.setState({ sceneImport: false });
    else setWhy(no);
  };
  return (
    <DialogFrame
      title="Scene from a project"
      width={480}
      onClose={close}
      actions={
        <>
          {client.pickProjectPath && (
            <Button disabled={busy} onClick={() => void browse()}>
              <FolderOpen size={14} aria-hidden />
              Browse…
            </Button>
          )}
          <Button variant="primary" disabled={!can || busy} onClick={() => void bring()}>
            {busy ? "Bringing it in…" : "Bring in"}
          </Button>
        </>
      }
    >
      {all.length === 0 ? (
        <p className={css.note}>There are no other projects in your list. {client.pickProjectPath ? "Choose Browse to find one." : ""}</p>
      ) : (
        <div className={css.files} role="radiogroup" aria-label="Projects">
          {all.map((c) => {
            const f = fits.get(c.file);
            const no = !ready(f) ? (typeof f === "object" ? f.failed : null) : f.why;
            return (
              <button key={c.file} type="button" className={css.file} role="radio" aria-checked={c.file === chosen} aria-disabled={no ? true : undefined} data-off={no ? "" : undefined} title={c.file} onClick={() => !no && (setChosen(c.file), setWhy(null))}>
                <i style={c.picture ? { backgroundImage: `url("${c.picture}")` } : undefined} />
                <span>
                  <strong>{c.name}</strong>
                  <small>{no ?? (ready(f) ? told(f) : "Looking at it…")}</small>
                </span>
              </button>
            );
          })}
        </div>
      )}
      {ready(fit) && fit.missing.length > 0 && <p className={css.lacks}>{fit.missing.length === 1 ? `${fit.missing[0]} can’t be read from here, so it will be missing in the scene.` : `${fit.missing.length} of its files can’t be read from here, so they will be missing in the scene.`}</p>}
      {why && (
        <p className={css.lacks} role="alert">
          {why}
        </p>
      )}
      <p className={css.note}>It goes in {at.after ? `after scene ${at.after}` : "at the next cut"}, with its media, fonts and effects. The project itself stays as it is, and its history stays there.</p>
    </DialogFrame>
  );
}

/** "0:58, 82 layers, 3 videos and pictures". */
function told({ seconds, layers, clips }: ProjectFit): string {
  const some = [layers && `${layers} ${layers === 1 ? "layer" : "layers"}`, clips && `${clips} ${clips === 1 ? "clip" : "clips"}`].filter(Boolean);
  return [formatCompact(Math.round(seconds * 30), 30), ...some].join(", ");
}
