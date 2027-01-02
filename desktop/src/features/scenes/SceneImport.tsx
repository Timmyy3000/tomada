import { useEffect, useRef, useState } from "react";
import { Check, Film, FolderOpen } from "lucide-react";
import type { FootageCopy, ProjectFit } from "../../adapter/client";
import { Button } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { rateValue } from "../../domain/edits";
import { byName, formatOf, formatProblem, isEmpty } from "../../domain/sceneEdits";
import { newSceneAt, wholeFilm } from "../../domain/scenes";
import { formatCompact } from "../../domain/time";
import { filmOf } from "../../domain/versions";
import { plainError } from "../../adapter/engine/errors";
import { formatBytes } from "../export/exportMath";
import { AllowFiles } from "../media/AllowMedia";
import { useEditor, useEditorApi } from "../../state/store";
import css from "./Scenes.module.css";

/** One that can be chosen: a recent project, or a file. */
interface Choice {
  file: string;
  name: string;
  picture?: string | undefined;
}
type Fits = ProjectFit | "asking" | "network" | { failed: string };
const nameOf = (path: string) => path.replace(/^.*[\\/]/, "").replace(/\.toma$/i, "");
const ready = (f: Fits | undefined): f is ProjectFit => typeof f === "object" && !("failed" in f);

/** The last window's leave to read, on its way out: the next one asks for its own only after that. */
let leaving: Promise<unknown> = Promise.resolve();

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
  // Closed, nothing of them may be read any more but what is being copied: also of one that was just being looked at.
  const working = useRef(new Set<Promise<unknown>>());
  const atWork = <T,>(work: Promise<T>) => {
    working.current.add(work);
    return work.finally(() => working.current.delete(work));
  };
  useEffect(() => {
    const [seen, work] = [asked.current, working.current];
    return () => {
      const coming = api.getState().footage?.files ?? [];
      const go = async () => {
        await Promise.allSettled(work);
        const out = [...seen].filter((f) => !coming.includes(f));
        if (out.length) await client.letGoProjects?.(mine, out);
      };
      leaving = go().catch((e: unknown) => console.warn("Tomada: what was allowed for the scenes stayed", e));
    };
  }, [api, client]); // eslint-disable-line react-hooks/exhaustive-deps
  const mine = filmOf(project.id);
  const listed: Choice[] = recents.filter((r) => !r.missing && r.id !== mine && r.path !== project.path).map((r) => ({ file: r.path, name: r.name, picture: r.thumbnailUrl }));
  // Files stand first, in the order they go in.
  const all = [...found, ...listed.filter((r) => !found.some((f) => f.file === r.file))];

  const look = async (file: string, ticked: boolean): Promise<Fits> => {
    try {
      return (await client.lookAtProject?.(mine, file, ticked)) === false ? "network" : await client.projectFits!(mine, file);
    } catch (e) {
      return { failed: plainError(e).text };
    }
  };
  const say = (file: string, f: Fits) => setFits((m) => new Map(m).set(file, f));
  // One after the other: each is read from its file.
  const files = all.map((c) => c.file).join("\n");
  useEffect(() => {
    let gone = false;
    void (async () => {
      await leaving;
      for (const file of files.split("\n").filter(Boolean)) {
        if (gone) return;
        if (asked.current.has(file)) continue;
        asked.current.add(file);
        say(file, "asking");
        say(file, await atWork(look(file, false)));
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
  // Ticked, the files in a project's own folder may be looked at: whether they are there is known only then.
  const opened = useRef(new Set<string>());
  const allow = async (file: string, copies: readonly FootageCopy[]) => {
    say(file, "asking");
    const now = await atWork(client.allowFootage!(mine, file, copies.map((c) => c.path)).then(() => look(file, true), (e: unknown) => ({ failed: plainError(e).text })));
    // Allowed, and still it can't be read: it is gone.
    const lacks = ready(now) ? now.copies?.find((c) => !c.allowed && copies.some((x) => x.path === c.path)) : undefined;
    const why = lacks && `${lacks.name} in it can’t be read from here.`;
    say(file, why && ready(now) ? { ...now, why, whyElse: why } : now);
  };
  useEffect(() => {
    for (const file of wanted) {
      const f = fits.get(file);
      // One on another computer is looked at only now.
      if (f === "network") say(file, "asking"), void atWork(look(file, true)).then((now) => say(file, now));
      const own = ready(f) ? f.copies?.filter((c) => !c.elsewhere && !c.allowed) : undefined;
      if (!client.allowFootage || !own?.length || opened.current.has(file)) continue;
      opened.current.add(file);
      void allow(file, own);
    }
  }); // eslint-disable-line react-hooks/exhaustive-deps
  const [question, setQuestion] = useState(false);
  const [goes, setGoes] = useState(false);
  /** Those whose files elsewhere the person didn't allow. */
  const [refused, setRefused] = useState<ReadonlySet<string>>(new Set());
  const picked = all.filter((c) => wanted.has(c.file)).sort(byName);
  // An empty film takes the size and rates of the first that comes in; the others have to have the same.
  const film = wholeFilm(project);
  const empty = isEmpty(film);
  const lead = !empty ? undefined : picked.find((c) => { const f = fits.get(c.file); return ready(f) && f.whyElse === null; });
  const leads = lead && (fits.get(lead.file) as ProjectFit).format;
  /** Why it can't come; null when it can, or isn't known yet. */
  const against = (f: Fits | undefined): string | null => {
    if (!f || typeof f === "string") return null;
    if ("failed" in f) return f.failed;
    return empty && f.format ? (f.whyElse ?? (leads ? formatProblem(f.format, leads, lead!.name) : null)) : f.why;
  };
  const stays = (file: string) => (refused.has(file) ? "It plays files that you didn’t allow." : against(fits.get(file)));
  /** Those that can't come in, by the reason. */
  const out = new Map<string, string[]>();
  for (const c of picked) {
    const no = against(fits.get(c.file));
    if (no) out.set(no, [...(out.get(no) ?? []), c.name]);
  }
  const coming = picked.filter((c) => !stays(c.file));
  const from = coming.flatMap((c) => {
    const fit = fits.get(c.file);
    return ready(fit) ? [{ file: c.file, name: c.name, fit }] : [];
  });
  const copies = [...new Map(from.flatMap((c) => c.fit.copies ?? []).map((c) => [c.hash, c])).values()];
  const bytes = copies.reduce((sum, c) => sum + c.bytes, 0);
  const room = from.find((c) => c.fit.room !== undefined)?.fit.room;
  const tight = room !== undefined && bytes > room;
  const ask = copies.filter((c) => c.elsewhere && !c.allowed);
  const over = from.filter((c) => c.fit.over);
  const effects = [...new Set(from.flatMap((c) => c.fit.effects ?? []))];
  const place = after ? `after scene ${after}` : empty ? "at the start" : "at the next cut";
  const can = coming.length > 0 && from.length === coming.length && !tight;
  const several = coming.length > 1;
  const bring = async () => {
    if (!can || busy) return;
    if (ask.length) return setQuestion(true);
    setBusy(true);
    setWhy(null);
    const no = await api.getState().importScenes(from);
    setBusy(false);
    if (no === null) api.setState({ sceneImport: false });
    else setWhy(no);
  };
  const answered = async (yes: boolean) => {
    const of = from.flatMap((c) => { const away = c.fit.copies?.filter((x) => x.elsewhere && !x.allowed) ?? []; return away.length ? [[c.file, away] as const] : []; });
    if (yes) for (const [file, away] of of) await allow(file, away);
    else setRefused((r) => new Set([...r, ...of.map(([file]) => file)]));
    setQuestion(false);
    setGoes(yes);
  };
  // Allowed, they come in without a second press, unless something is missing or hasn't room now.
  useEffect(() => {
    if (!goes) return;
    setGoes(false);
    if (!ask.length) void bring();
  }); // eslint-disable-line react-hooks/exhaustive-deps
  if (question) return <AllowFiles name={listOf(from.filter((c) => c.fit.copies?.some((x) => x.elsewhere && !x.allowed)).map((c) => c.name))} files={ask} onAnswer={answered} />;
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
            // Ticked again, one is asked again.
            const again = refused.has(c.file);
            const on = !no && !again && wanted.has(c.file);
            return (
              <button key={c.file} type="button" className={css.file} role="checkbox" aria-checked={on} aria-disabled={no ? true : undefined} data-off={no ? "" : undefined} title={c.file} onClick={() => !no && !busy && (again ? setRefused((r) => new Set([...r].filter((x) => x !== c.file))) : toggle(c.file))}>
                <i style={c.picture ? { backgroundImage: `url("${c.picture}")` } : undefined}>{!c.picture && <Film size={16} aria-hidden />}</i>
                <span>
                  <strong>{c.name}</strong>
                  <small>{(again ? stays(c.file) : no) ?? (ready(f) ? told(f) : f === "network" ? "On the network. Tick it to look at it." : "Looking at it…")}</small>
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
              {listOf(names)} {names.length === 1 ? "stays out:" : "stay out. For each:"} {no.replace(/^It/, "it")}
            </p>
          ))}
        </div>
      )}
      {why && (
        <p className={css.lacks} role="alert">
          {why}
        </p>
      )}
      {bytes > 0 &&
        (tight ? (
          <p className={css.lacks} role="status">
            This needs {formatBytes(bytes)}, and {formatBytes(room)} is free on this film’s drive. {several ? "Untick some, or make room." : "Make room first."}
          </p>
        ) : (
          <p className={css.note}>
            {copies.length === 1 ? "1 file" : `${copies.length} files`}, {formatBytes(bytes)}, will be copied into this film’s folder.
          </p>
        ))}
      {over.length > 0 && <p className={css.note}>{over.length === 1 ? `${over[0]!.name} runs ${past(over[0]!.fit.over!)} past its target length.` : `${over.length} run past their target length.`} Nothing is cut.</p>}
      {effects.length > 0 && <p className={css.note}>{listOf(effects)} {effects.length === 1 ? "is an effect" : "are effects"} from another computer. You’ll be asked about {effects.length === 1 ? "it" : "them"} afterwards.</p>}
      {leads && formatProblem(leads, formatOf(film), "") && (
        <p className={css.note}>
          The film gets the size of {lead!.name}: {leads.width} × {leads.height}, {Math.round(rateValue(leads.rate) * 1000) / 1000} frames a second.
        </p>
      )}
      {coming.length > 0 && (
        <p className={css.note}>
          {several ? `They go in ${place}, in order of name. The projects themselves don’t change.` : `It goes in ${place}. The project itself doesn’t change.`}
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
function told({ seconds, layers, clips, over, copies }: ProjectFit): string {
  const bytes = (copies ?? []).reduce((sum, c) => sum + c.bytes, 0);
  const some = [layers && `${layers} ${layers === 1 ? "layer" : "layers"}`, clips && `${clips} ${clips === 1 ? "clip" : "clips"}`, over && `${past(over)} past its target`, bytes > 0 && `${formatBytes(bytes)} to copy`].filter(Boolean);
  return [formatCompact(Math.round(seconds * 30), 30), ...some].join(", ");
}
