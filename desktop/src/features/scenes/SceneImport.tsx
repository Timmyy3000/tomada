import { useEffect, useRef, useState } from "react";
import { Check, Film, FolderOpen } from "lucide-react";
import type { ProjectFit } from "../../adapter/client";
import { Button } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { byName } from "../../domain/sceneEdits";
import { newSceneAt, wholeFilm } from "../../domain/scenes";
import { formatCompact } from "../../domain/time";
import { filmOf } from "../../domain/versions";
import { plainError } from "../../adapter/engine/errors";
import { useEditor, useEditorApi } from "../../state/store";
import css from "./Scenes.module.css";

/** One that can be chosen: a recent project, or a file. */
interface Choice {
  file: string;
  name: string;
  picture?: string | undefined;
}
type Fits = ProjectFit | "asking" | { failed: string };
const nameOf = (path: string) => path.replace(/^.*[\\/]/, "").replace(/\.toma$/i, "");
const ready = (f: Fits | undefined): f is ProjectFit => typeof f === "object" && !("failed" in f);
/** Why it can't come; null when it can, or isn't known yet. */
const against = (f: Fits | undefined): string | null => (typeof f !== "object" ? null : "failed" in f ? f.failed : f.why);

/** Mounted with the editor; shows while the store says so. */
export function SceneImportHost() {
  const open = useEditor((s) => s.sceneImport);
  return open ? <SceneImport /> : null;
}

/**
 * Bring other projects in as scenes, one after the other by their names. Each is asked about first: one of another size
 * or rate stays in the list and says why it can't come, and the others go in without it. The projects aren't touched.
 */
function SceneImport() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project)!;
  const client = useEditor((s) => s.client);
  const recents = useEditor((s) => s.recents);
  const [found, setFound] = useState<Choice[]>([]);
  const [fits, setFits] = useState<ReadonlyMap<string, Fits>>(new Map());
  const [wanted, setWanted] = useState<ReadonlySet<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [why, setWhy] = useState<string | null>(null);
  const asked = useRef(new Set<string>());
  const close = () => !busy && api.setState({ sceneImport: false });

  useEffect(() => void api.getState().loadHome(), [api]);
  const mine = filmOf(project.id);
  const listed: Choice[] = recents.filter((r) => !r.missing && r.id !== mine && r.path !== project.path).map((r) => ({ file: r.path, name: r.name, picture: r.thumbnailUrl }));
  // Files stand first, in the order they go in.
  const all = [...found, ...listed.filter((r) => !found.some((f) => f.file === r.file))];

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
  const choose = async () => {
    const paths = await client.pickProjectPaths!().catch((e: unknown) => (setWhy(plainError(e).text), []));
    if (!paths.length) return;
    setWhy(null);
    setFound((f) => [...f, ...paths.filter((p) => !f.some((c) => c.file === p)).map((p) => listed.find((r) => r.file === p) ?? { file: p, name: nameOf(p) })].sort(byName));
    setWanted((w) => new Set([...w, ...paths]));
  };
  const toggle = (file: string) => {
    setWhy(null);
    setWanted((w) => new Set(w.has(file) ? [...w].filter((f) => f !== file) : [...w, file]));
  };
  const picked = all.filter((c) => wanted.has(c.file)).sort(byName);
  /** Those that stay out, by the reason. */
  const out = new Map<string, string[]>();
  for (const c of picked) {
    const no = against(fits.get(c.file));
    if (no) out.set(no, [...(out.get(no) ?? []), c.name]);
  }
  const coming = picked.filter((c) => !against(fits.get(c.file)));
  const from = coming.flatMap((c) => {
    const fit = fits.get(c.file);
    return ready(fit) ? [{ file: c.file, name: c.name, fit }] : [];
  });
  const can = coming.length > 0 && from.length === coming.length;
  const missing = [...new Set(from.flatMap((c) => c.fit.missing))];
  const several = coming.length > 1;
  const bring = async () => {
    if (!can || busy) return;
    setBusy(true);
    setWhy(null);
    const no = await api.getState().importScenes(from);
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
          {client.pickProjectPaths && (
            <Button disabled={busy} onClick={() => void choose()}>
              <FolderOpen size={14} aria-hidden />
              Choose files…
            </Button>
          )}
          <Button variant="primary" disabled={!can || busy} onClick={() => void bring()}>
            {busy ? (several ? "Bringing them in…" : "Bringing it in…") : several ? `Bring in ${coming.length}` : "Bring in"}
          </Button>
        </>
      }
    >
      {all.length === 0 ? (
        <p className={css.note}>There are no other projects in your list. {client.pickProjectPaths ? "Find them with Choose files." : ""}</p>
      ) : (
        <div className={css.files} role="group" aria-label="Projects">
          {all.map((c) => {
            const f = fits.get(c.file);
            const no = against(f);
            const on = !no && wanted.has(c.file);
            return (
              <button key={c.file} type="button" className={css.file} role="checkbox" aria-checked={on} aria-disabled={no ? true : undefined} data-off={no ? "" : undefined} title={c.file} onClick={() => !no && !busy && toggle(c.file)}>
                <i style={c.picture ? { backgroundImage: `url("${c.picture}")` } : undefined}>{!c.picture && <Film size={16} aria-hidden />}</i>
                <span>
                  <strong>{c.name}</strong>
                  <small>{no ?? (ready(f) ? told(f) : "Looking at it…")}</small>
                </span>
                {!no && <b>{on && <Check size={12} strokeWidth={3} aria-hidden />}</b>}
              </button>
            );
          })}
        </div>
      )}
      {out.size > 0 && (
        <div className={css.lacks} role="status">
          {[...out].map(([no, names]) => (
            <p key={no}>
              {listOf(names)} {names.length === 1 ? "stays" : "stay"} out. {no}
            </p>
          ))}
        </div>
      )}
      {missing.length > 0 && <p className={css.lacks}>{missing.length === 1 ? `${missing[0]} can’t be read from here, so it will be missing in the scene.` : `${missing.length} files can’t be read from here, so they will be missing in the ${several ? "scenes" : "scene"}.`}</p>}
      {why && (
        <p className={css.lacks} role="alert">
          {why}
        </p>
      )}
      <p className={css.note}>
        {several
          ? `They go in ${at.after ? `after scene ${at.after}` : "at the next cut"}, one after the other by their names, with their media, fonts and effects. The projects themselves stay as they are, and their history stays there.`
          : `It goes in ${at.after ? `after scene ${at.after}` : "at the next cut"}, with its media, fonts and effects. The project itself stays as it is, and its history stays there.`}
      </p>
    </DialogFrame>
  );
}

/** "Part 3", "Part 3 and Part 5", "Part 3, Part 5 and 4 others". */
function listOf(names: readonly string[]): string {
  const shown = names.length > 4 ? [...names.slice(0, 3), `${names.length - 3} others`] : names;
  return shown.length === 1 ? shown[0]! : `${shown.slice(0, -1).join(", ")} and ${shown.at(-1)}`;
}

/** "0:58, 82 layers, 3 videos and pictures". */
function told({ seconds, layers, clips }: ProjectFit): string {
  const some = [layers && `${layers} ${layers === 1 ? "layer" : "layers"}`, clips && `${clips} ${clips === 1 ? "clip" : "clips"}`].filter(Boolean);
  return [formatCompact(Math.round(seconds * 30), 30), ...some].join(", ");
}
