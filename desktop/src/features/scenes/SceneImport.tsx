import { useEffect, useRef, useState } from "react";
import { Check, Film, FolderOpen } from "lucide-react";
import type { ProjectFit } from "../../adapter/client";
import { Button } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { rateValue } from "../../domain/edits";
import { byName, formatOf, formatProblem, isEmpty } from "../../domain/sceneEdits";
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

  const { after } = newSceneAt(wholeFilm(project), api.getState().frame);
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
  // An empty film takes the size and rates of the first that comes in; the others have to have the same.
  const film = wholeFilm(project);
  const empty = isEmpty(film);
  const lead = !empty ? undefined : picked.find((c) => { const f = fits.get(c.file); return ready(f) && f.whyElse === null; });
  const leads = lead && (fits.get(lead.file) as ProjectFit).format;
  /** Why it can't come; null when it can, or isn't known yet. */
  const against = (f: Fits | undefined): string | null => {
    if (!f || f === "asking") return null;
    if ("failed" in f) return f.failed;
    return empty && f.format ? (f.whyElse ?? (leads ? formatProblem(f.format, leads, "the first one") : null)) : f.why;
  };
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
  const over = from.filter((c) => c.fit.over);
  const effects = [...new Set(from.flatMap((c) => c.fit.effects ?? []))];
  const place = after ? `after scene ${after}` : empty ? "at the start" : "at the next cut";
  const can = coming.length > 0 && from.length === coming.length;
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
      {why && (
        <p className={css.lacks} role="alert">
          {why}
        </p>
      )}
      {over.length > 0 && <p className={css.note}>{over.length === 1 ? `${over[0]!.name} runs ${past(over[0]!.fit.over!)} past its target length.` : `${over.length} of them run past their target length, as the list says.`} Nothing is cut.</p>}
      {effects.length > 0 && <p className={css.note}>{listOf(effects)} {effects.length === 1 ? "is an effect" : "are effects"} made on another computer. {effects.length === 1 ? "It stays" : "They stay"} off until you allow {effects.length === 1 ? "it" : "them"}, and Tomada asks you when {several ? "they are" : "it is"} in.</p>}
      {leads && formatProblem(leads, formatOf(film), "") && (
        <p className={css.note}>
          The film is empty, so it gets the size of {lead!.name}: {leads.width} × {leads.height}, {Math.round(rateValue(leads.rate) * 1000) / 1000} frames a second.
        </p>
      )}
      {coming.length > 0 && (
        <p className={css.note}>
          {several
            ? `They go in ${place}, one after the other by their names, with their media, fonts and effects. The projects themselves stay as they are, and their history stays there.`
            : `It goes in ${place}, with its media, fonts and effects. The project itself stays as it is, and its history stays there.`}
        </p>
      )}
    </DialogFrame>
  );
}

/** "2 s", "0.04 s". */
const past = (seconds: number) => `${seconds < 1 ? Number(seconds.toPrecision(1)) : Math.round(seconds * 10) / 10} s`;

/** "Part 3", "Part 3 and Part 5", "Part 3, Part 5 and 4 others". */
function listOf(names: readonly string[]): string {
  const shown = names.length > 4 ? [...names.slice(0, 3), `${names.length - 3} others`] : names;
  return shown.length === 1 ? shown[0]! : `${shown.slice(0, -1).join(", ")} and ${shown.at(-1)}`;
}

/** "0:58, 82 layers, 3 videos and pictures". */
function told({ seconds, layers, clips, over }: ProjectFit): string {
  const some = [layers && `${layers} ${layers === 1 ? "layer" : "layers"}`, clips && `${clips} ${clips === 1 ? "clip" : "clips"}`, over && `${past(over)} past its target`].filter(Boolean);
  return [formatCompact(Math.round(seconds * 30), 30), ...some].join(", ");
}
