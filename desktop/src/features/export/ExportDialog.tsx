import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { ArrowLeft, ChevronRight, CircleCheck, Film, Folder, TriangleAlert, X } from "lucide-react";
import type { ExportSettings } from "../../adapter/client";
import { Button, IconButton } from "../../components/Button";
import { Select, type Option } from "../../components/Select";
import { sequenceDuration } from "../../domain/edits";
import { formatCompact, SEP } from "../../domain/time";
import type { Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { posterUrl } from "../media/posters";
import { formatBytes, missingOriginals, presetOf, presets, safeName, timeLeft, videoBytes, type PresetId } from "./exportMath";
import styles from "./ExportDialog.module.css";

const FOCUSABLE = 'button:not(:disabled):not([tabindex="-1"]), input, [tabindex="0"]';

/** Mounted with the editor: the Export dialog while the store says it is open. */
export function ExportHost() {
  const open = useEditor((s) => s.exportOpen);
  const project = useEditor((s) => s.project);
  return open && project ? <ExportDialog project={project} /> : null;
}

type View = "form" | "settings" | "missing";

/**
 * Export (20): a video of the whole timeline, or an Editable project folder with every version and the original media.
 * Either is made from the project as it was when the button was pressed; where the client exports apart, editing goes
 * on and the dialog can close while it runs. A missing original stops it until it is located.
 */
export function ExportDialog({ project }: { project: Project }) {
  const api = useEditorApi();
  const client = api.getState().client;
  const titleId = useId();
  const boxRef = useRef<HTMLDivElement>(null);
  const exporting = useEditor((s) => s.exporting);
  const progress = useEditor((s) => s.exportProgress);
  const done = useEditor((s) => s.lastExport);
  const toast = useEditor((s) => s.toast);
  const startedAt = useEditor((s) => s.exportStartedAt);
  const [returnTo] = useState(() => (document.activeElement instanceof HTMLElement ? document.activeElement : null));
  // The copy made of this project, running, done or refused; the dialog opens on it.
  const copy = useEditor((s) => (s.projectCopy?.projectId === project.id ? s.projectCopy : null));
  const copying = useEditor((s) => s.projectCopy?.status === "running");
  const [tab, setTab] = useState<"video" | "project">(copy ? "project" : "video");
  const [view, setView] = useState<View>("form");
  const [name, setName] = useState(`${safeName(project.name) || "Export"}.mp4`);
  const [folderName, setFolderName] = useState(safeName(project.name) || "Project");
  const [settings, setSettings] = useState<ExportSettings>(() => presets(project)[0]!.settings);
  const [failed, setFailed] = useState<string | null>(null);
  const [copySize, setCopySize] = useState<number | null>(null);
  const cancelled = useRef(false);
  /** The written file or folder Windows couldn't open or show, when it was last asked to. */
  const [unreached, setUnreached] = useState<string | null>(null);
  const reach = (open: ((path: string) => Promise<void>) | undefined, path: string) => {
    setUnreached(null);
    open?.call(client, path).catch(() => setUnreached(path));
  };
  const unreachedNote = (path: string) =>
    unreached === path && (
      <p className={styles.problem} role="alert">
        Windows couldn’t open it. It may have been moved or deleted.
      </p>
    );

  const seq = project.sequence;
  const seconds = sequenceDuration(seq) / seq.fps;
  const folders = client.exportFolders?.(project.id) ?? { video: ["exports"], project: [] };
  const settingsBlocked = api.getState().unsupported("exportSettings");
  const projectBlocked = api.getState().unsupported("exportProject") ?? (client.exportProject ? null : "This version of Tomada can't make an editable copy.");
  // One at a time: the status bar shows, and cancels, a single export or copy.
  const exportBlocked = api.getState().unsupported("export") ?? (copying ? "Wait until the editable copy is done, or cancel it." : null);
  // A copy also needs what the engine named: an original another version uses, or one that isn't the same file any more.
  const lacking = tab === "project" && copy?.status === "failed" ? (copy.originals ?? []) : [];
  const missing = missingOriginals(project, lacking);
  const preset = presetOf(project, settings);
  const nameProblem = !safeName(name.replace(/\.mp4$/i, "")) ? "Give the video a name." : null;
  const folderProblem = !safeName(folderName) ? "Give the folder a name." : null;

  const close = () => {
    api.getState().closeExport();
    if (returnTo?.isConnected) returnTo.focus();
  };
  const closeRef = useRef(close);
  closeRef.current = close;

  useEffect(() => {
    boxRef.current?.querySelector<HTMLElement>("[data-autofocus]")?.focus();
  }, [view, tab, exporting, !!done, copy?.status]);
  useEffect(() => {
    if (tab !== "project" || copySize !== null || projectBlocked || !client.projectCopySize) return;
    let live = true;
    void client.projectCopySize(project.id).then((n) => live && setCopySize(n), () => {});
    return () => {
      live = false;
    };
  }, [tab, copySize, projectBlocked, client, project.id]);
  // Time left counts from the first progress, never from the press (preparing isn't rendering).
  // Back on the form once a located original is found again.
  useEffect(() => {
    if (view !== "missing" || missing.length) return;
    if (tab === "project") api.getState().clearProjectCopy();
    setView("form");
  }, [view, missing.length, tab, api]);
  // A copy refused for its originals shows them, whether it was refused now or while the dialog was closed.
  useEffect(() => {
    if (lacking.length) setView("missing");
  }, [lacking.length]);
  // Keys behind the dialog never reach the editor.
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      const box = boxRef.current;
      if (!box || (e.target instanceof Node && box.contains(e.target))) return;
      e.stopPropagation();
      e.preventDefault();
      if (e.key === "Escape") closeRef.current();
      else if (e.key === "Tab") box.querySelector<HTMLElement>(FOCUSABLE)?.focus();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    e.stopPropagation();
    if (e.key === "Escape" && !document.querySelector('[role="listbox"]')) {
      e.preventDefault();
      if (view === "settings") setView("form");
      else close();
      return;
    }
    if (e.key !== "Tab") return;
    const focusables = [...(boxRef.current?.querySelectorAll<HTMLElement>(FOCUSABLE) ?? [])];
    const i = focusables.indexOf(document.activeElement as HTMLElement);
    e.preventDefault();
    focusables[(i + (e.shiftKey ? -1 : 1) + focusables.length) % focusables.length]?.focus();
  };

  const exportVideo = async () => {
    if (missing.length) return setView("missing");
    setFailed(null);
    cancelled.current = false;
    const r = await api.getState().exportVideo({ name, ...(preset === "match" || settingsBlocked ? {} : { settings }) });
    // A cancel is the user's own; the status bar says nothing was saved. Anything else shows here.
    if (!r && !cancelled.current) setFailed(api.getState().toast?.text ?? "Couldn't export.");
  };
  const createCopy = () => {
    if (missing.length) return setView("missing");
    void api.getState().copyProject(safeName(folderName));
  };

  let body: ReactNode;
  let footer: ReactNode;
  const showVideoDone = !exporting && done && tab === "video";
  if (exporting) {
    const percent = Math.floor(progress?.percent ?? 0);
    const left = progress && startedAt !== null ? timeLeft(progress.percent, Date.now() - startedAt) : null;
    body = (
      <div className={styles.status}>
        <h3 className={styles.statusTitle} aria-live="polite">
          <Film size={20} aria-hidden className={styles.accentIcon} />
          Exporting video
        </h3>
        <FileLine name={name} folders={folders.video} />
        <div className={styles.bar} role="progressbar" aria-label="Exporting video" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} aria-valuetext={`${percent}%`}>
          <span style={{ width: `${percent}%` }} />
        </div>
        <div className={styles.barMeta}>
          <strong>{progress ? `${percent}%` : "Starting…"}</strong>
          <span>{left ?? (progress ? "Working out the time left…" : "")}</span>
        </div>
        <p className={styles.note}>{client.backgroundExport ? "You can keep editing. New changes won’t be included in this export." : "Edits wait until the export is done."}</p>
      </div>
    );
    footer = (
      <div className={styles.actions}>
        {client.backgroundExport && <Button
            onClick={() => {
              cancelled.current = true;
              api.getState().cancelExport();
            }}
          >
            Cancel export
          </Button>}
        {client.backgroundExport && (
          <Button variant="primary" data-autofocus onClick={close}>
            Keep editing
          </Button>
        )}
      </div>
    );
  } else if (showVideoDone) {
    const demo = done.warnings.includes("Demo mode writes no file.");
    const noOpen = demo ? "Demo mode writes no file." : "Opening files needs the Tomada desktop app.";
    body = (
      <div className={styles.status}>
        <div role="status">
          <h3 className={styles.statusTitle}>
          <CircleCheck size={20} aria-hidden className={styles.okIcon} />
          Video exported
        </h3>
        </div>
        <FileLine name={done.fileName} folders={folders.video} />
        <p className={styles.facts}>
          {[formatCompact(Math.round(done.seconds * seq.fps), seq.fps), "MP4", `${done.width} × ${done.height}`].join(SEP)}
        </p>
        {demo && <p className={styles.note}>Demo mode writes no file.</p>}
        <div className={styles.inline}>
          <Button variant="primary" disabled={demo || !client.openPath} title={demo || !client.openPath ? noOpen : undefined} onClick={() => reach(client.openPath, done.path)}>
            Play video
          </Button>
          <Button disabled={demo || !client.revealPath} title={demo || !client.revealPath ? noOpen : undefined} onClick={() => reach(client.revealPath, done.path)}>
            Show in folder
          </Button>
        </div>
        {unreachedNote(done.path)}
      </div>
    );
    footer = (
      <div className={styles.actions}>
        <Button data-autofocus onClick={close}>
          Done
        </Button>
      </div>
    );
  } else if (view === "missing" && missing[0]) {
    const m = missing[0];
    const asset = project.media.find((a) => a.id === m.assetId)!;
    const locate = api.getState().mediaFix(asset) === "locate";
    const forCopy = tab === "project";
    const back = () => {
      api.getState().clearProjectCopy();
      setView("form");
    };
    body = (
      <div className={styles.status}>
        <div role="alert">
          <h3 className={styles.statusTitle}>
          <TriangleAlert size={20} aria-hidden className={styles.warnIcon} />
          {m.changed ? "Original media changed" : "Original media missing"}
        </h3>
        </div>
        <p className={styles.fileName}>{m.name}</p>
        <p className={styles.note}>
          {m.changed
            ? "The file has changed since it was imported, and a copy needs the original. Put the original back, then try again."
            : `The original file isn’t where the project expects it. Locate it to ${forCopy ? "make the copy" : "export the video"}.`}
        </p>
        <p className={styles.used}>
          {m.ranges.length ? (
            <>
              <strong>Used at</strong> {m.ranges.join(SEP)}
            </>
          ) : (
            "Used in another version of this project."
          )}
        </p>
        {missing.length > 1 && <p className={styles.note}>{missing.length - 1} more missing after this one.</p>}
        <div className={styles.stack}>
          {m.changed ? (
            <Button
              variant="primary"
              data-autofocus
              onClick={() => {
                back();
                void api.getState().copyProject(safeName(folderName));
              }}
            >
              Try again
            </Button>
          ) : (
            <Button variant="primary" data-autofocus disabled={!locate} title={locate ? undefined : "Locating media needs the Tomada desktop app."} onClick={() => void api.getState().fixMedia(m.assetId)}>
              Locate original
            </Button>
          )}
        </div>
      </div>
    );
    footer = (
      <div className={styles.actions}>
        <Button onClick={back}>Cancel</Button>
      </div>
    );
  } else if (tab === "video" && view === "settings") {
    const set = (patch: Partial<ExportSettings>) => setSettings((s) => ({ ...s, ...patch }));
    const field = <T extends string>(label: string, value: T, options: Option<T>[], change: (v: T) => void) => (
      <div className={styles.settingRow}>
        <span className={styles.settingLabel}>{label}</span>
        <Select label={label} className={styles.select ?? ""} value={value} options={options} onChange={change} />
      </div>
    );
    const { width, height } = seq.frame;
    const sizes = [...new Map([[`${width}x${height}`, `${width} × ${height}`], ["3840x2160", "3840 × 2160"], ["1920x1080", "1920 × 1080"], ["1280x720", "1280 × 720"]])].map(([value, label]) => ({ value, label }));
    const rates = [...new Set([seq.fps, 24, 25, 30, 60])].map((f) => ({ value: String(f), label: `${Number(f.toFixed(3))} fps` }));
    body = (
      <div className={styles.settings}>
        <h3 className={styles.settingsTitle}>
          <IconButton label="Back to export" onClick={() => setView("form")}>
            <ArrowLeft size={16} />
          </IconButton>
          Video settings
        </h3>
        <fieldset className={styles.plain} disabled={!!settingsBlocked} title={settingsBlocked ?? undefined}>
          {field("Resolution", `${settings.width}x${settings.height}`, sizes, (v) => {
            const [w, h] = v.split("x").map(Number);
            set({ width: w!, height: h! });
          })}
          {field("Frame rate", String(settings.fps), rates, (v) => set({ fps: Number(v) }))}
          {field("Format", settings.format, [{ value: "mp4-h264", label: `MP4${SEP}H.264` }], (v) => set({ format: v }))}
          {field("Bitrate", String(settings.bitrateMbps), ["4", "8", "10", "20", "40"].map((v) => ({ value: v, label: `${v} Mbps` })), (v) => set({ bitrateMbps: Number(v) }))}
          {field("Audio", settings.audio, [{ value: "aac-stereo", label: `AAC${SEP}Stereo` }, { value: "none", label: "No audio" }], (v) => set({ audio: v }))}
          {field("Captions", settings.captions, [{ value: "off", label: "Off" }, { value: "burn", label: "Burned in" }], (v) => set({ captions: v }))}
        </fieldset>
        {settingsBlocked && <p className={styles.note}>{settingsBlocked}</p>}
      </div>
    );
    footer = (
      <>
        <Estimate bytes={videoBytes(settings, seconds)} />
        <div className={styles.actions}>
          <Button variant="primary" data-autofocus onClick={() => setView("form")}>
            Done
          </Button>
        </div>
      </>
    );
  } else if (tab === "video") {
    // Where the client exports only at the project's own settings, Match project is the one preset there is.
    const presetOptions: Option<PresetId>[] = settingsBlocked
      ? [{ value: "match", label: "Match project" }]
      : [...presets(project).map((p) => ({ value: p.id, label: p.label })), ...(preset === "custom" ? [{ value: "custom" as const, label: "Custom" }] : [])];
    body = (
      <div className={styles.form}>
        <Label text="Name" htmlFor={`${titleId}-name`} />
        <input
          id={`${titleId}-name`}
          className={styles.input}
          data-autofocus
          value={name}
          aria-invalid={!!nameProblem}
          spellCheck={false}
          onChange={(e) => setName(e.target.value)}
          onBlur={() => !/\.mp4$/i.test(name) && safeName(name) && setName(`${name}.mp4`)}
        />
        {nameProblem && <p className={styles.problem}>{nameProblem}</p>}
        <Label text="Save to" />
        <Folders parts={folders.video} reason="Videos go to the workspace’s exports folder for now." />
        <Label text="Preset" />
        <Select
          label="Preset"
          className={styles.wide ?? ""}
          value={preset}
          options={presetOptions}
          onChange={(v) => !settingsBlocked && v !== "custom" && setSettings(presets(project).find((p) => p.id === v)!.settings)}
        />
        <div className={styles.formatLine}>
          <span>{["MP4", "H.264", settings.audio === "none" ? "No audio" : "AAC"].join(SEP)}</span>
          <button type="button" className={styles.link} onClick={() => setView("settings")}>
            Settings <ChevronRight size={16} aria-hidden />
          </button>
        </div>
        {settingsBlocked && <p className={styles.note}>{settingsBlocked}</p>}
        {failed && (
          <p className={styles.problem} role="alert">
            {failed}
          </p>
        )}
      </div>
    );
    footer = (
      <>
        <Estimate bytes={videoBytes(settings, seconds)} />
        <div className={styles.actions}>
          <Button onClick={close}>Cancel</Button>
          <Button variant="primary" disabled={!!exportBlocked || !!nameProblem || seq.clips.length === 0} title={exportBlocked ?? (seq.clips.length ? undefined : "There's nothing on the timeline to export yet.")} onClick={() => void exportVideo()}>
            Export video
          </Button>
        </div>
      </>
    );
  } else if (copy?.status === "running") {
    const percent = Math.floor(copy.progress?.percent ?? 0);
    const stage = copy.progress?.stage;
    body = (
      <div className={styles.status}>
        <h3 className={styles.statusTitle} aria-live="polite">
          <Folder size={20} aria-hidden className={styles.accentIcon} />
          Creating editable copy
        </h3>
        <FileLine name={copy.folder} folders={folders.project} />
        <div className={styles.bar} role="progressbar" aria-label="Creating the editable copy" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} aria-valuetext={`${percent}%`}>
          <span style={{ width: `${percent}%` }} />
        </div>
        <div className={styles.barMeta}>
          <strong>{copy.progress ? `${percent}%` : "Starting…"}</strong>
          <span>{stage && stage !== "done" ? `${stage[0]!.toUpperCase()}${stage.slice(1)}…` : ""}</span>
        </div>
        <p className={styles.note}>{client.backgroundExport ? "You can keep editing. New changes won’t be included in this copy." : "Edits wait until the copy is done."}</p>
      </div>
    );
    footer = (
      <div className={styles.actions}>
        <Button onClick={() => api.getState().cancelProjectCopy()}>Cancel copy</Button>
        {client.backgroundExport && (
          <Button variant="primary" data-autofocus onClick={close}>
            Keep editing
          </Button>
        )}
      </div>
    );
  } else {
    const path = [...folders.project, safeName(folderName) || "…"];
    const blocked = projectBlocked ?? (copying ? "Another project is being copied. Wait until that’s done, or cancel it." : null);
    body =
      copy?.status === "done" ? (
        <div className={styles.status}>
          <div role="status">
            <h3 className={styles.statusTitle}>
            <CircleCheck size={20} aria-hidden className={styles.okIcon} />
            Editable copy created
          </h3>
          </div>
          <p className={styles.crumbs}>{copy.result.path}</p>
          <p className={styles.facts}>{formatBytes(copy.result.bytes)}</p>
          {copy.result.leftOut?.length ? (
            <p className={styles.note}>
              Left out, because the original is missing or changed and the project doesn’t use it now: {copy.result.leftOut.join(", ")}.
            </p>
          ) : null}
          <div className={styles.inline}>
            <Button disabled={!client.revealPath} title={client.revealPath ? undefined : "Opening folders needs the Tomada desktop app."} onClick={() => reach(client.revealPath, copy.result.path)}>
              Show in folder
            </Button>
          </div>
          {unreachedNote(copy.result.path)}
        </div>
      ) : (
        <div className={styles.form}>
          <Label text="Folder name" htmlFor={`${titleId}-folder`} />
          <input
            id={`${titleId}-folder`}
            className={styles.input}
            data-autofocus
            value={folderName}
            aria-invalid={!!folderProblem}
            spellCheck={false}
            disabled={!!projectBlocked}
            onChange={(e) => setFolderName(e.target.value)}
          />
          {folderProblem && <p className={styles.problem}>{folderProblem}</p>}
          <Label text="Save to" />
          <Folders parts={folders.project.length ? folders.project : ["Not set"]} reason="Copies go to this folder for now." />
          <p className={styles.path}>{path.join(" / ")}</p>
          <p className={styles.note}>Includes every version, the edit history and the original media files.</p>
          <p className={styles.fine}>Chat history and credentials are excluded.</p>
          {projectBlocked && <p className={styles.note}>{projectBlocked}</p>}
          {copy?.status === "failed" && (
            <p className={styles.problem} role="alert">
              Couldn’t create the copy. {copy.error}
            </p>
          )}
        </div>
      );
    footer =
      copy?.status === "done" ? (
        <div className={styles.actions}>
          <Button data-autofocus onClick={close}>
            Done
          </Button>
        </div>
      ) : (
        <>
          <Estimate bytes={copySize} />
          <div className={styles.actions}>
            <Button onClick={close}>Cancel</Button>
            <Button variant="primary" disabled={!!blocked || !!folderProblem} title={blocked ?? undefined} onClick={createCopy}>
              Create copy
            </Button>
          </div>
        </>
      );
  }

  const tabs = !exporting && !showVideoDone && view === "form" && !(tab === "project" && (copy?.status === "running" || copy?.status === "done"));
  const poster = firstPoster(project);
  return (
    <div className={styles.scrim} onPointerDown={(e) => e.target === e.currentTarget && close()}>
      <div ref={boxRef} className={styles.box} role="dialog" aria-modal="true" aria-labelledby={titleId} onKeyDown={onKeyDown}>
        <header className={styles.head}>
          <h2 id={titleId} className={styles.title}>
            Export
          </h2>
          {!exporting && (
            <IconButton label="Close" onClick={close}>
              <X size={16} />
            </IconButton>
          )}
        </header>
        <div className={styles.columns}>
          <aside className={styles.summary} aria-label="What is exported">
            <div className={styles.poster}>{poster ? <img src={poster} alt="" /> : null}</div>
            <h3 className={styles.projectName}>{project.name}</h3>
            <p className={styles.meta}>Entire timeline{SEP}{formatCompact(sequenceDuration(seq), seq.fps)}</p>
            {tab === "video" && (
              <p className={styles.meta}>
                {[`${seq.frame.width} × ${seq.frame.height}`, `${Number(seq.fps.toFixed(3))} fps`, "Stereo"].join(SEP)}
              </p>
            )}
          </aside>
          <section className={styles.main}>
            {tabs && (
              <div className={styles.segments} role="tablist" aria-label="What to export">
                {(
                  [
                    ["video", "Video"],
                    ["project", "Editable project"],
                  ] as const
                ).map(([id, label]) => (
                  <button key={id} type="button" role="tab" aria-selected={tab === id} className={styles.segment} onClick={() => setTab(id)}>
                    {label}
                  </button>
                ))}
              </div>
            )}
            {body}
          </section>
        </div>
        <footer className={styles.foot}>{footer}</footer>
        {toast && exporting && <span className="visually-hidden">{toast.text}</span>}
      </div>
    </div>
  );
}

function Label({ text, htmlFor }: { text: string; htmlFor?: string }) {
  return htmlFor ? (
    <label className={styles.label} htmlFor={htmlFor}>
      {text}
    </label>
  ) : (
    <span className={styles.label}>{text}</span>
  );
}

function Folders({ parts, reason }: { parts: string[]; reason: string }) {
  return (
    <div className={styles.folder} title={reason}>
      <span>{parts.join(" / ")}</span>
      <Folder size={16} aria-hidden />
    </div>
  );
}

function FileLine({ name, folders }: { name: string; folders: string[] }) {
  return (
    <>
      <p className={styles.fileName}>{name}</p>
      <p className={styles.crumbs}>{folders.join(" / ")}</p>
    </>
  );
}

function Estimate({ bytes }: { bytes: number | null }) {
  return <span className={styles.estimate}>{bytes === null ? "" : `Estimated size${SEP}${formatBytes(bytes)}`}</span>;
}

/** The first picture on the timeline, as the summary's still. */
function firstPoster(project: Project): string | undefined {
  const clips = [...project.sequence.clips].sort((a, b) => a.start - b.start);
  for (const c of clips) {
    const asset = project.media.find((m) => m.id === c.assetId);
    if (asset && asset.kind !== "audio") {
      const url = posterUrl(asset);
      if (url) return url;
    }
  }
  return undefined;
}
