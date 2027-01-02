import { assetOf } from "../../domain/clips";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { ArrowLeft, Check, Film, Folder, Minus, Play, TriangleAlert } from "lucide-react";
import type { ExportQuality, ExportSettings } from "../../adapter/client";
import { joinNative } from "../../adapter/host/paths";
import { Button, IconButton } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { OverlayScroll } from "../../components/OverlayScroll";
import { Select, type Option } from "../../components/Select";
import { Switch } from "../../components/Switch";
import { Tabs } from "../../components/Tabs";
import { TextField } from "../../components/TextField";
import { sequenceDuration } from "../../domain/edits";
import { filmProject } from "../../domain/scenes";
import { formatCompact, SEP } from "../../domain/time";
import type { Project } from "../../domain/types";
import { SYSTEM } from "../../platform";
import { fileOf, MAIN, titleOf, versionOf } from "../../domain/versions";
import { NOT_FAST, useEditor, useEditorApi } from "../../state/store";
import { posterUrl } from "../media/posters";
import { formatBytes, missingOriginals, presetOf, presets, QUALITIES, safeName, timeLeft, videoBytes, type PresetId } from "./exportMath";
import styles from "./ExportDialog.module.css";

/** Mounted with the editor: the Export dialog, or its small card, while the store says it is open. */
export function ExportHost() {
  const open = useEditor((s) => s.exportOpen);
  const project = useEditor((s) => s.project);
  const api = useEditorApi();
  // Each opening starts afresh, also the one Export makes of a card that is already up.
  const [opening, setOpening] = useState(0);
  useEffect(() => api.subscribe((s, was) => s.exportOpen && !was.exportOpen && setOpening((n) => n + 1)), [api]);
  return open && project ? <ExportDialog key={opening} project={project} /> : null;
}

type View = "form" | "settings" | "missing";

/**
 * Export: a video of the whole timeline, or an editable project folder with every version and the original media.
 * Either is made from the project as it was when the button was pressed. While it runs, and when it has ended, a small
 * card under the Export button stands in for the dialog, and editing goes on. A missing original stops it until located.
 */
export function ExportDialog({ project: shown }: { project: Project }) {
  // A scene that is open is a part of it: the whole film goes out.
  const project = useMemo(() => filmProject(shown), [shown]);
  const api = useEditorApi();
  const client = api.getState().client;
  const exporting = useEditor((s) => s.exporting);
  const job = useEditor((s) => s.exportJob);
  // The one running may be another project's: then its name, picture and end are too.
  const others = job !== null && job.project.id !== project.id;
  // Opened again on its own project, a running one is as it was asked for, also to be tried again.
  const [asked] = useState(() => (exporting && !others ? job?.asked : undefined));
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
  // Each version's export has a name of its own, so that nobody mistakes one for the other.
  const [name, setName] = useState(() => {
    if (asked?.name) return asked.name.replace(/\.mp4$/i, "");
    const at = versionOf(project.id);
    const version = at === MAIN ? "" : ` - ${titleOf(at, api.getState().versions.find((v) => v.name === at)?.title)}`;
    return safeName(project.name + version) || "Export";
  });
  const [folderName, setFolderName] = useState(safeName(project.name) || "Project");
  const [settings, setSettings] = useState<ExportSettings>(() => asked?.settings ?? presets(project)[0]!.settings);
  const [quality, setQuality] = useState<ExportQuality>(asked?.quality ?? "standard");
  /** Offered once the graphics card has shown that it can; never on by itself. */
  const [fastWorks, setFastWorks] = useState(false);
  const [wantsFast, setWantsFast] = useState(!!asked?.fast);
  const fast = fastWorks && wantsFast && quality === "standard";
  const [failed, setFailed] = useState<string | null>(null);
  const [copySize, setCopySize] = useState<number | null>(null);
  /** The written file or folder Windows couldn't open or show, when it was last asked to. */
  const [unreached, setUnreached] = useState<string | null>(null);
  const reach = (open: ((path: string) => Promise<void>) | undefined, path: string) => {
    setUnreached(null);
    open?.call(client, path).catch(() => setUnreached(path));
  };
  const unreachedNote = (path: string) =>
    unreached === path && (
      <p className={styles.problem} role="alert">
        {SYSTEM} couldn’t open it. It may have been moved or deleted.
      </p>
    );

  const seq = project.sequence;
  const seconds = sequenceDuration(seq) / seq.fps;
  const folders = client.exportFolders?.(project.id) ?? { video: [], project: [] };
  const settingsBlocked = api.getState().unsupported("exportSettings");
  const projectBlocked = api.getState().unsupported("exportProject") ?? (client.exportProject ? null : "This version of Tomada can’t make an editable copy.");
  // One at a time: the status bar shows, and cancels, a single export or copy.
  const exportBlocked = api.getState().unsupported("export") ?? (copying ? "Wait until the editable copy is done, or cancel it." : null);
  // A copy also needs what the engine named: an original another version uses, or one that isn't the same file any more.
  const lacking = tab === "project" && copy?.status === "failed" ? (copy.originals ?? []) : [];
  const missing = missingOriginals(project, lacking);
  const preset = presetOf(project, settings);
  const base = name.replace(/\.mp4$/i, "");
  const nameProblem = !safeName(base) ? "Give the video a name." : null;
  const fileName = `${base}.mp4`;
  const folderProblem = !safeName(folderName) ? "Give the folder a name." : null;

  const close = () => {
    api.getState().closeExport();
    if (returnTo?.isConnected) returnTo.focus();
  };
  // Whether Export's card or its dialog had the focus, read before this render changes what is on screen. No other
  // dialog counts: a job that ends must not take the focus from someone typing in Settings.
  const inside = !!(document.activeElement?.closest("[data-export]") || ownDialog()?.contains(document.activeElement));
  // A job can end by itself, also in a card opened after it began: what it ended with is taken up here.
  const [wasExporting, setWasExporting] = useState(exporting);
  /** A job cancelled while its card is up, or done for another project: the card goes, and the status line says it. */
  const [cancelledElsewhere, setCancelledElsewhere] = useState(false);
  const [copyWas, setCopyWas] = useState(copy?.status);
  /** A copy refused while the focus was elsewhere stays a card: no dialog comes up over someone at work. */
  const [held, setHeld] = useState(false);
  if (wasExporting !== exporting) {
    setWasExporting(exporting);
    if (!exporting && !done) {
      // A cancel says so in the status bar, and so does whatever became of another project's; anything else is why it failed.
      if (others || toast?.outcome === "ok") setCancelledElsewhere(true);
      else setFailed(toast?.text ?? "Couldn’t export.");
    }
  }
  if (copyWas !== copy?.status) {
    setCopyWas(copy?.status);
    if (copyWas === "running" && !copy) setCancelledElsewhere(true);
    setHeld(copyWas === "running" && copy?.status === "failed" && !inside);
  }
  useEffect(() => {
    if (cancelledElsewhere) api.getState().closeExport();
  }, [cancelledElsewhere, api]);
  // A new view takes the focus to its main control. A card that changes by itself takes it only if it had it.
  const mounted = useRef(false);
  useEffect(() => {
    const to = document.querySelector<HTMLElement>("[data-export-focus]");
    if (!mounted.current || inside || to?.closest('[aria-modal="true"]')) to?.focus();
    mounted.current = true;
  }, [view, tab, exporting, !!done, !!failed, copy?.status, held]);
  useEffect(() => {
    if (tab !== "project" || copySize !== null || projectBlocked || !client.projectCopySize) return;
    let live = true;
    void client.projectCopySize(project.id).then((n) => live && setCopySize(n), () => {});
    return () => {
      live = false;
    };
  }, [tab, copySize, projectBlocked, client, project.id]);
  const empty = seconds === 0;
  useEffect(() => {
    if (empty || !client.canExportFast) return;
    let live = true;
    void client.canExportFast(project.id).then((works) => live && setFastWorks(works), () => {});
    return () => {
      live = false;
    };
  }, [empty, client, project.id]);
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
  // Escape leaves the settings first, then the dialog, wherever in the dialog the focus is (its head and foot too).
  useEffect(() => {
    if (view !== "settings") return;
    const onKey = (e: globalThis.KeyboardEvent) => {
      const at = e.target as Element;
      // An open list closes first, by itself.
      if (e.key !== "Escape" || at.closest?.('[role="listbox"]') || !ownDialog()?.contains(at)) return;
      e.preventDefault();
      e.stopPropagation();
      setView("form");
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [view]);
  const exportVideo = async () => {
    if (missing.length) return setView("missing");
    setFailed(null);
    setCancelledElsewhere(false);
    await api.getState().exportVideo({ name: fileName, quality, ...(fast ? { fast } : {}), ...(preset === "match" || settingsBlocked ? {} : { settings }) });
  };
  const createCopy = () => {
    if (missing.length) return setView("missing");
    void api.getState().copyProject(safeName(folderName));
  };

  const poster = firstPoster(project);
  const length = formatCompact(sequenceDuration(seq), seq.fps);

  // ---- the card
  const card = (thumb: { title: ReactNode; sub: ReactNode; done?: boolean }, rest: ReactNode, of = project) => (
    <Card poster={firstPoster(of)} title={thumb.title} sub={thumb.sub} done={thumb.done} onClose={close}>
      {rest}
    </Card>
  );
  const progressBar = (label: string, percent: number) => (
    <div className={styles.bar} role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent} aria-valuetext={`${percent}%`}>
      <span style={{ transform: `scaleX(${percent / 100})` }} />
    </div>
  );
  const runningRow = (status: ReactNode, cancel: ReactNode) => (
    <div className={styles.cardRow}>
      <span className={styles.status}>{status}</span>
      {client.backgroundExport && (
        <Button variant="quiet" data-export-focus onClick={close}>
          Keep editing
        </Button>
      )}
      {cancel}
    </div>
  );

  if (exporting) {
    const percent = Math.floor(progress?.percent ?? 0);
    const left = progress && startedAt !== null ? timeLeft(progress.percent, Date.now() - startedAt) : null;
    return card(
      { title: "Exporting", sub: job?.asked.name ?? fileName },
      <>
        {progressBar("Exporting video", percent)}
        {runningRow(
          progress ? (left ?? "Working out the time left…") : "Starting…",
          client.backgroundExport && (
            <Button
              variant="quiet"
              aria-label="Cancel export"
              onClick={() => {
                // The cancel takes a moment; no dialog comes up when it lands.
                api.getState().cancelExport();
                close();
              }}
            >
              Cancel
            </Button>
          ),
        )}
        <p className={styles.note}>{others ? (fileOf(job.project.id) === fileOf(project.id) ? "From another version of this project." : `From your project “${job.project.name}”.`) : client.backgroundExport ? "Edits made now aren’t included." : "Edits wait until the export is done."}</p>
        {toast && <span className="visually-hidden">{toast.text}</span>}
      </>,
      job?.project,
    );
  }
  if (done && tab === "video") {
    const demo = done.warnings.includes("Demo mode writes no file.");
    const noOpen = demo ? "Demo mode writes no file." : "Opening files needs the Tomada desktop app.";
    return card(
      { title: <span role="status">Exported</span>, sub: done.fileName, done: true },
      <>
        {demo && <p className={styles.note}>Demo mode writes no file.</p>}
        {done.fast === false && <p className={styles.note}>{NOT_FAST}</p>}
        <div className={`${styles.cardRow} ${styles.results}`}>
          <Button variant="primary" aria-label="Play video" disabled={demo || !client.openPath} title={demo || !client.openPath ? noOpen : undefined} onClick={() => reach(client.openPath, done.path)}>
            <Play size={13} aria-hidden />
            Play
          </Button>
          <Button disabled={demo || !client.revealPath} title={demo || !client.revealPath ? noOpen : undefined} onClick={() => reach(client.revealPath, done.path)}>
            Show in folder
          </Button>
          <Button variant="quiet" className={styles.end} data-export-focus onClick={close}>
            Done
          </Button>
        </div>
        {unreachedNote(done.path)}
      </>,
    );
  }
  if (failed && tab === "video" && view !== "missing") {
    const change = (to: View) => {
      setFailed(null);
      setView(to);
    };
    return card(
      {
        title: (
          <>
            <TriangleAlert size={15} aria-hidden className={styles.warnIcon} />
            Couldn’t export
          </>
        ),
        sub: fileName,
      },
      <>
        <p className={styles.said} role="alert">
          {failed}
        </p>
        <div className={styles.cardRow}>
          <Button variant="primary" data-export-focus disabled={!!exportBlocked} title={exportBlocked ?? undefined} onClick={() => void exportVideo()}>
            Try again
          </Button>
          <Button onClick={() => change("settings")}>Change settings</Button>
          <Button variant="quiet" className={styles.end} onClick={close}>
            Close
          </Button>
        </div>
      </>,
    );
  }
  if (tab === "project" && copy?.status === "running") {
    const percent = Math.floor(copy.progress?.percent ?? 0);
    const stage = copy.progress?.stage;
    return card(
      { title: "Making an editable copy", sub: copy.folder },
      <>
        {progressBar("Creating the editable copy", percent)}
        {runningRow(
          <span>{!copy.progress ? "Starting…" : stage && stage !== "done" ? `${stage[0]!.toUpperCase()}${stage.slice(1)}…` : ""}</span>,
          <Button
            variant="quiet"
            aria-label="Cancel copy"
            onClick={() => {
              api.getState().cancelProjectCopy();
              close();
            }}
          >
            Cancel
          </Button>,
        )}
        <p className={styles.note}>{client.backgroundExport ? "Edits made now aren’t included." : "Edits wait until the copy is done."}</p>
      </>,
    );
  }
  if (tab === "project" && copy?.status === "done" && view !== "missing") {
    return card(
      { title: <span role="status">Editable copy made</span>, sub: <span title={copy.result.path}>{`${copy.folder}, ${formatBytes(copy.result.bytes)}`}</span> },
      <>
        {copy.result.leftOut?.length ? (
          <p className={styles.note}>Left out, because the original is missing or changed and the project doesn’t use it now: {copy.result.leftOut.join(", ")}.</p>
        ) : null}
        <div className={`${styles.cardRow} ${styles.results}`}>
          <Button
            variant="primary"
            disabled={!client.revealPath}
            title={client.revealPath ? undefined : "Opening folders needs the Tomada desktop app."}
            onClick={() => reach(client.revealPath, copy.result.path)}
          >
            Show in folder
          </Button>
          <Button variant="quiet" className={styles.end} data-export-focus onClick={close}>
            Done
          </Button>
        </div>
        {unreachedNote(copy.result.path)}
      </>,
    );
  }

  if (tab === "project" && held && copy?.status === "failed") {
    return card(
      {
        title: (
          <>
            <TriangleAlert size={15} aria-hidden className={styles.warnIcon} />
            Couldn’t make the copy
          </>
        ),
        sub: copy.folder,
      },
      <>
        <p className={styles.said} role="alert">
          {copy.originals?.length ? "Original media is missing or has changed." : copy.error}
        </p>
        <div className={styles.cardRow}>
          <Button variant="primary" data-export-focus onClick={() => setHeld(false)}>
            Show details
          </Button>
          <Button variant="quiet" className={styles.end} onClick={close}>
            Close
          </Button>
        </div>
      </>,
    );
  }

  // ---- the dialog
  let body: ReactNode;
  let footer: ReactNode;
  const estimate = (bytes: number | null) => <span className={styles.estimate}>{bytes === null ? "" : `About ${formatBytes(bytes)}`}</span>;
  const exportButton = (focus: boolean) => (
    <Button
      variant="primary"
      data-export-focus={focus || undefined}
      data-first={focus || undefined}
      disabled={!!exportBlocked || !!nameProblem || seconds === 0}
      title={exportBlocked ?? (seconds ? undefined : "There’s nothing on the timeline to export yet.")}
      onClick={() => void exportVideo()}
    >
      Export video
    </Button>
  );

  if (view === "missing" && missing[0]) {
    const forCopy = tab === "project";
    const changed = missing.some((m) => m.changed);
    const back = () => {
      api.getState().clearProjectCopy();
      setView("form");
    };
    body = (
      <>
        <div role="alert">
          <h3 className={`${styles.head} ${styles.first}`}>{missing.length > 1 ? `${missing.length} original files are needed` : changed ? "Original media changed" : "Original media missing"}</h3>
        </div>
        <p className={styles.said}>
          {missing.every((m) => m.changed)
            ? "The file has changed since it was imported, and a copy needs the original. Put the original back, then try again."
            : `The original file isn’t where the project expects it. Locate it to ${forCopy ? "make the copy" : "export the video"}.`}
        </p>
        <OverlayScroll as="ul" wrapperClassName={styles.lostScroll} className={styles.lost}>
          {missing.map((m, i) => {
            const asset = project.media.find((a) => a.id === m.assetId)!;
            const locate = api.getState().mediaFix(asset) === "locate";
            const thumb = posterUrl(asset);
            return (
              <li key={m.assetId}>
                <span className={styles.lostThumb}>{thumb && <img src={thumb} alt="" />}</span>
                <span className={styles.lostText}>
                  <strong>{m.name}</strong>
                  <span>
                    {m.changed ? "Changed since import. " : ""}
                    {m.ranges.length ? `Used at ${m.ranges.join(SEP)}` : "Used in another version of this project."}
                  </span>
                </span>
                {!m.changed && (
                  <Button
                    aria-label={missing.length > 1 ? `Locate original: ${m.name}` : "Locate original"}
                    data-export-focus={i === 0 || undefined}
                    disabled={!locate}
                    title={locate ? undefined : "Locating media needs the Tomada desktop app."}
                    onClick={() => void api.getState().fixMedia(m.assetId)}
                  >
                    Locate
                  </Button>
                )}
              </li>
            );
          })}
        </OverlayScroll>
        {changed && !missing.every((m) => m.changed) && <p className={styles.note}>For a changed file, put the original back, then try again.</p>}
      </>
    );
    footer = (
      <>
        <Button variant="quiet" onClick={back}>
          Back
        </Button>
        {changed && (
          <Button
            variant="primary"
            data-export-focus={missing.every((m) => m.changed) || undefined}
            onClick={() => {
              back();
              void api.getState().copyProject(safeName(folderName));
            }}
          >
            Try again
          </Button>
        )}
      </>
    );
  } else if (tab === "video" && view === "settings") {
    const set = (patch: Partial<ExportSettings>) => setSettings((s) => ({ ...s, ...patch }));
    const field = <T extends string>(label: string, value: T, options: Option<T>[], change: (v: T) => void) => (
      <div className={styles.settingRow}>
        <span className={styles.settingLabel}>{label}</span>
        <div className={styles.settingValue}>
          <Select label={label} value={value} options={options} onChange={change} />
        </div>
      </div>
    );
    const { width, height } = seq.frame;
    const sizes = [...new Map([[`${width}x${height}`, `${width} × ${height}`], ["3840x2160", "3840 × 2160"], ["1920x1080", "1920 × 1080"], ["1280x720", "1280 × 720"]])].map(([value, label]) => ({ value, label }));
    const rates = [...new Set([seq.fps, 24, 25, 30, 60])].map((f) => ({ value: String(f), label: `${Number(f.toFixed(3))} fps` }));
    body = (
      <>
        <div className={styles.settingsTitle}>
          <IconButton label="Back to export" data-export-focus onClick={() => setView("form")}>
            <ArrowLeft size={17} />
          </IconButton>
          <h3>Settings</h3>
        </div>
        <fieldset className={styles.plain} disabled={!!settingsBlocked} title={settingsBlocked ?? undefined}>
          {field("Resolution", `${settings.width}x${settings.height}`, sizes, (v) => {
            const [w, h] = v.split("x").map(Number);
            set({ width: w!, height: h! });
          })}
          {field("Frame rate", String(settings.fps), rates, (v) => set({ fps: Number(v) }))}
          {field("Format", settings.format, [{ value: "mp4-h264", label: "MP4, H.264" }], (v) => set({ format: v }))}
          {field("Bitrate", String(settings.bitrateMbps), ["4", "8", "10", "20", "40"].map((v) => ({ value: v, label: `${v} Mbps` })), (v) => set({ bitrateMbps: Number(v) }))}
          {field("Audio", settings.audio, [{ value: "aac-stereo", label: "AAC, stereo" }, { value: "none", label: "No audio" }], (v) => set({ audio: v }))}
          <div className={styles.settingRow}>
            <span className={styles.settingLabel}>Captions</span>
            <span className={styles.captions}>
              {settings.captions === "burn" ? "Burned into the picture" : "Off"}
              <Switch label="Captions" checked={settings.captions === "burn"} onChange={(on) => set({ captions: on ? "burn" : "off" })} />
            </span>
          </div>
        </fieldset>
        {settingsBlocked && <p className={styles.note}>{settingsBlocked}</p>}
      </>
    );
    footer = (
      <>
        {estimate(videoBytes(settings, seconds, quality))}
        {exportButton(false)}
      </>
    );
  } else if (tab === "video") {
    // Where the client exports only at the project's own settings, Match project is the one preset there is.
    const rows: { id: PresetId; label: string; settings: ExportSettings }[] = settingsBlocked
      ? presets(project).slice(0, 1)
      : [...presets(project), ...(preset === "custom" ? [{ id: "custom" as const, label: "Custom", settings }] : [])];
    body =
      seconds === 0 ? (
        <>
          <h3 className={styles.head}>Nothing to export yet</h3>
          <p className={styles.said}>Put a clip on the timeline and it can be exported as a video. An editable project can be made at any time.</p>
        </>
      ) : (
        <>
          <span className={styles.label}>Name</span>
          <TextField
            label="Name"
            unit=".mp4"
            value={name}
            why={nameProblem ?? undefined}
            spellCheck={false}
            data-export-focus
            data-first
            onChange={(e) => setName(e.target.value)}
            onBlur={() => setName(base)}
          />
          <SaveTo parts={folders.video} path={folders.path} />
          <span className={styles.label}>Quality</span>
          <Select label="Quality" value={quality} options={QUALITIES} onChange={setQuality} className={styles.quality!} />
          {fastWorks && (
            <div className={styles.fast}>
              <span>Fast export</span>
              <Switch label="Fast export" checked={fast} disabled={quality !== "standard"} onChange={setWantsFast} />
              <p>{quality === "standard" ? "Your graphics card makes the file. Quicker for footage, hardly for 3D." : "Only in Standard quality."}</p>
            </div>
          )}
          <div className={styles.presets} role="radiogroup" aria-label="Preset">
            {rows.map((p) => (
              <label key={p.id} className={styles.preset}>
                <input type="radio" name="preset" aria-label={p.label} checked={preset === p.id || !!settingsBlocked} onChange={() => setSettings(p.settings)} />
                <span className={styles.presetText}>
                  <span>{p.label}</span>
                  <span>
                    {p.settings.width} × {p.settings.height}, {Number(p.settings.fps.toFixed(3))} fps
                  </span>
                </span>
                <span className={styles.size}>{formatBytes(videoBytes(p.settings, seconds, quality))}</span>
              </label>
            ))}
          </div>
          {settingsBlocked && <p className={styles.note}>{settingsBlocked}</p>}
        </>
      );
    footer = (
      <>
        {seconds > 0 && (
          <Button variant="quiet" onClick={() => setView("settings")}>
            Settings
          </Button>
        )}
        {exportButton(false)}
      </>
    );
  } else {
    const copyName = safeName(folderName) || "…";
    const blocked = projectBlocked ?? (copying ? "Another project is being copied. Wait until that’s done, or cancel it." : null);
    body = (
      <>
        <span className={styles.label}>Folder name</span>
        <TextField
          label="Folder name"
          value={folderName}
          why={folderProblem ?? undefined}
          spellCheck={false}
          disabled={!!projectBlocked}
          data-export-focus
          data-first
          onChange={(e) => setFolderName(e.target.value)}
        />
        <SaveTo parts={folders.project.length ? [...folders.project, copyName] : []} path={folders.path && joinNative(folders.path, copyName)} />
        <ul className={styles.goes}>
          <li>
            <Check size={15} aria-hidden />
            <strong>Goes with it</strong>
            <span>
              Every version, the whole history and the {project.media.length} original media {project.media.length === 1 ? "file" : "files"}
            </span>
          </li>
          <li>
            <Minus size={15} aria-hidden />
            <strong>Stays here</strong>
            <span>Chats, sign-ins and review notes</span>
          </li>
        </ul>
        {projectBlocked && <p className={styles.note}>{projectBlocked}</p>}
        {copy?.status === "failed" && (
          <p className={styles.problem} role="alert">
            Couldn’t create the copy. {copy.error}
          </p>
        )}
      </>
    );
    footer = (
      <>
        {estimate(copySize)}
        <Button variant="primary" disabled={!!blocked || !!folderProblem} title={blocked ?? undefined} onClick={createCopy}>
          Create copy
        </Button>
      </>
    );
  }

  return (
    <DialogFrame title="Export" width={920} foot={22} onClose={close} actions={footer}>
      <div className={styles.columns} data-export-view>
        <aside className={styles.summary} aria-label="What is exported">
          <div className={styles.poster}>{poster ? <img src={poster} alt="" /> : <Film size={28} strokeWidth={1.4} aria-hidden />}</div>
          <div className={styles.caption}>
            <h3>{project.name}</h3>
            <p>Whole timeline, {length}</p>
          </div>
        </aside>
        <section className={styles.main}>
          {view === "form" && (
            <Tabs
              label="What to export"
              className={styles.tabs}
              value={tab}
              onChange={setTab}
              options={[
                { value: "video", label: "Video" },
                { value: "project", label: "Editable project" },
              ]}
            />
          )}
          {body}
        </section>
      </div>
    </DialogFrame>
  );
}

/** Export's dialog, the whole of it: the frame draws its head and foot around what is marked. */
const ownDialog = () => document.querySelector("[data-export-view]")?.closest('[role="dialog"]') ?? null;

/** The job under the Export button. It is beside the editor, not over it: keys and clicks elsewhere go on as ever. */
function Card({ poster, title, sub, done, onClose, children }: { poster: string | undefined; title: ReactNode; sub: ReactNode; done?: boolean | undefined; onClose: () => void; children: ReactNode }) {
  return createPortal(
    <div
      role="dialog"
      aria-label="Export"
      data-export
      className={styles.card}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }}
    >
      <div className={styles.cardHead}>
        <span className={styles.thumb}>{poster && <img src={poster} alt="" />}</span>
        <span className={styles.cardText}>
          <h3 aria-live="polite">
            {title}
          </h3>
          <span>{sub}</span>
        </span>
        {done && (
          <span className={styles.tick} aria-hidden>
            <svg width="14" height="14" viewBox="0 0 24 24">
              <path d="m5 12.5 4.5 4.5L19 7.5" />
            </svg>
          </span>
        )}
      </div>
      {children}
    </div>,
    document.body,
  );
}

/** Where it goes. A long place is shortened before its last folder; the hover text and a screen reader have all of it. */
function SaveTo({ parts, path }: { parts: string[]; path: string | undefined }) {
  if (parts.length === 0) return null;
  return (
    <>
      <span className={styles.label}>Save to</span>
      <div className={styles.folder} title={path}>
        <Folder size={15} aria-hidden />
        <span className={styles.place} aria-hidden>
          {parts.length > 1 && <span>{parts.slice(0, -1).join(" > ")}</span>}
          <span>{(parts.length > 1 ? " > " : "") + parts.at(-1)}</span>
        </span>
        <span className="visually-hidden">{path ?? parts.join(", ")}</span>
      </div>
    </>
  );
}

/** The first picture on the timeline, as the summary's still. */
export function firstPoster(project: Project): string | undefined {
  const clips = [...project.sequence.clips].sort((a, b) => a.start - b.start);
  for (const c of clips) {
    const asset = assetOf(project.media, c);
    if (asset && asset.kind !== "audio") {
      const url = posterUrl(asset);
      if (url) return url;
    }
  }
  return undefined;
}
