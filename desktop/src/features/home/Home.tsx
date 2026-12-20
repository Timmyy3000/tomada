import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { CircleAlert, Ellipsis, Search, Settings, TriangleAlert, X } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { DemoBadge } from "../../components/DemoBadge";
import { Popover } from "../../components/Popover";
import { WindowControls } from "../../components/WindowControls";
import { formatDuration } from "../../domain/time";
import type { RecentProject } from "../../domain/types";
import { useEditor, useEditorApi, type Theme } from "../../state/store";
import { useSwitchTheme } from "../../app/themeTransition";
import { NewProjectDialog } from "./NewProjectDialog";
import { classifyDrag, classifyFiles, relativeDay, type DragVerdict } from "./homeLogic";
import { kindOf } from "../../adapter/probe";
import { listenFileDrops } from "../../adapter/host/fileDrop";
import styles from "./Home.module.css";
import { OverlayScroll } from "../../components/OverlayScroll";

const PRINTS = ["/demo/street.jpg", "/demo/product.jpg", "/demo/interview.jpg"];

export function Home() {
  const api = useEditorApi();
  const recents = useEditor((s) => s.recents);
  const busy = useEditor((s) => s.busy);
  const homeError = useEditor((s) => s.homeError);
  const mode = useEditor((s) => s.client.mode);
  const defaultFolder = useEditor((s) => s.client.defaultFolder);

  const [query, setQuery] = useState("");
  const [dialogOpen, setDialogOpen] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [removed, setRemoved] = useState<RecentProject | null>(null);
  const [drag, setDrag] = useState<DragVerdict | null>(null);
  const mediaInput = useRef<HTMLInputElement>(null);
  const projectInput = useRef<HTMLInputElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);

  const sorted = useMemo(() => [...recents].sort((a, b) => b.openedAt - a.openedAt), [recents]);
  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    return q ? sorted.filter((r) => r.name.toLowerCase().includes(q) || r.folder.toLowerCase().includes(q)) : sorted;
  }, [sorted, query]);
  const sharedNames = useMemo(() => {
    const counts = new Map<string, number>();
    for (const r of recents) counts.set(r.name.toLowerCase(), (counts.get(r.name.toLowerCase()) ?? 0) + 1);
    return new Set([...counts].filter(([, n]) => n > 1).map(([k]) => k));
  }, [recents]);

  const openTomaFile = useCallback(
    (file: File) => {
      const stem = file.name.replace(/\.toma$/i, "");
      const match = api.getState().recents.find((r) => r.name.toLowerCase() === stem.toLowerCase() && !r.missing);
      if (match) {
        setNotice(null);
        void api.getState().openProject(match.id);
        return;
      }
      setNotice(
        mode === "demo"
          ? "Opening .toma files needs the Tomada engine. Demo mode can only open projects listed under Recent."
          : "Opening a project by file isn't connected yet. Open it from Recent.",
      );
    },
    [api, mode],
  );

  const startFromFiles = useCallback(
    (files: File[]) => {
      if (!files.length) return;
      setNotice(null);
      const verdict = classifyFiles(files);
      if (verdict.kind === "invalid") setNotice(verdict.message);
      else if (verdict.kind === "project") openTomaFile(files[0]!);
      else void api.getState().createFromFiles(files);
    },
    [api, openTomaFile],
  );

  // Whole-window drag and drop.
  useEffect(() => {
    let depth = 0;
    let cancelled = false;
    const isFileDrag = (e: DragEvent) => !!e.dataTransfer && Array.from(e.dataTransfer.types).includes("Files");
    const onEnter = (e: DragEvent) => {
      if (!isFileDrag(e)) return;
      e.preventDefault();
      if (depth++ === 0) {
        cancelled = false;
        setDrag(classifyDrag(e.dataTransfer!));
      }
    };
    const onOver = (e: DragEvent) => {
      if (!isFileDrag(e)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = cancelled ? "none" : "copy";
    };
    const onLeave = (e: DragEvent) => {
      if (!isFileDrag(e)) return;
      depth = Math.max(0, depth - 1);
      if (depth === 0) setDrag(null);
    };
    const onDrop = (e: DragEvent) => {
      if (!isFileDrag(e)) return;
      e.preventDefault();
      depth = 0;
      setDrag(null);
      if (cancelled) return;
      startFromFiles(Array.from(e.dataTransfer!.files));
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && depth > 0) {
        cancelled = true;
        setDrag(null);
      }
    };
    window.addEventListener("dragenter", onEnter);
    window.addEventListener("dragover", onOver);
    window.addEventListener("dragleave", onLeave);
    window.addEventListener("drop", onDrop);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("dragenter", onEnter);
      window.removeEventListener("dragover", onOver);
      window.removeEventListener("dragleave", onLeave);
      window.removeEventListener("drop", onDrop);
      window.removeEventListener("keydown", onKey);
    };
  }, [startFromFiles]);

  // Desktop app: Tauri takes OS file drags before the page (no HTML5 drop events) and gives real paths.
  const startFromPaths = useCallback(
    (paths: string[]) => {
      const named = paths.map((path) => ({ path, name: path.split(/[\\/]/).pop() ?? path, type: "" }));
      setNotice(null);
      const verdict = classifyFiles(named);
      if (verdict.kind === "invalid") return setNotice(verdict.message);
      if (verdict.kind === "media") return void api.getState().createFromPaths(named.filter((f) => kindOf(f)).map((f) => f.path));
      const same = (x: string) => x.replace(/\\/g, "/").toLowerCase();
      const match = api.getState().recents.find((r) => same(r.path) === same(paths[0]!) && !r.missing);
      if (match) void api.getState().openProject(match.id);
      else setNotice("Opening a project by file isn't connected yet. Open it from Recent.");
    },
    [api],
  );
  useEffect(() => {
    if ((globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ === undefined) return;
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    let gone = false;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      cancelled = true;
      setDrag(null);
    };
    window.addEventListener("keydown", onKey);
    void listenFileDrops((e) => {
      if (e.type === "enter") {
        cancelled = false;
        setDrag(classifyFiles(e.paths.map((path) => ({ name: path.split(/[\\/]/).pop() ?? path, type: "" }))));
      } else if (e.type === "leave") setDrag(null);
      else if (e.type === "drop") {
        setDrag(null);
        if (!cancelled) startFromPaths(e.paths);
      }
    })
      .then((stop) => {
        if (gone) stop();
        else unlisten = stop;
      })
      .catch((err: unknown) => console.warn("Tomada: file drops from the OS are unavailable:", err));
    return () => {
      gone = true;
      unlisten?.();
      window.removeEventListener("keydown", onKey);
    };
  }, [startFromPaths]);

  // Ctrl/Cmd+N new project, Ctrl/Cmd+O open project.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (dialogOpen || !(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return;
      const k = e.key.toLowerCase();
      if (k === "n") {
        e.preventDefault();
        setDialogOpen(true);
      } else if (k === "o") {
        e.preventDefault();
        projectInput.current?.click();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [dialogOpen]);

  useEffect(() => {
    if (!removed) return;
    const t = setTimeout(() => setRemoved(null), 10_000);
    return () => clearTimeout(t);
  }, [removed]);

  const remove = async (r: RecentProject) => {
    await api.getState().removeRecent(r.id);
    setRemoved(r);
  };
  const undoRemove = async () => {
    if (!removed) return;
    await api.getState().undoRemoveRecent(removed);
    setRemoved(null);
  };

  const errorText = notice ?? homeError;
  const remedy = notice ? null : homeError && /any more|couldn't be found/.test(homeError) ? "Use Locate… on its card, or remove it from Recent." : homeError ? "Try again, or choose different files." : null;

  return (
    <div className={styles.page}>
      <header className={styles.top} data-tauri-drag-region>
        <div className={styles.wordmark} data-tauri-drag-region="deep">
          <Mark />
          <span>tomada</span>
        </div>
        <div className={styles.topRight} data-tauri-drag-region>
          {mode === "demo" && <DemoBadge detail="sample projects, nothing is saved" />}
          <div className={styles.search}>
            <Search size={16} aria-hidden className={styles.muted} />
            <input
              ref={searchInput}
              type="search"
              aria-label="Search projects"
              placeholder="Search projects"
              value={query}
              onChange={(e) => setQuery(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape" && query) {
                  e.stopPropagation();
                  setQuery("");
                }
              }}
            />
            {query && (
              <IconButton
                label="Clear search"
                className={styles.clear}
                onClick={() => {
                  setQuery("");
                  searchInput.current?.focus();
                }}
              >
                <X size={16} aria-hidden />
              </IconButton>
            )}
          </div>
          <SettingsButton />
        </div>
        <WindowControls className={styles.windowControls} />
      </header>

      <div className={styles.content}>
        <OverlayScroll as="main" wrapperClassName={styles.surfaceWrap} className={[styles.surface, drag && styles.dragging, drag?.kind === "invalid" && styles.dragInvalid].filter(Boolean).join(" ")}>
          {drag ? (
            <DropState verdict={drag} />
          ) : (
            <>
              {/* While a project opens or is created, its actions wait (dimmed, out of the tab order). */}
              <section className={styles.start} aria-labelledby="start-heading" inert={!!busy} data-busy={busy ? "" : undefined}>
                <div className={styles.startLeft}>
                  <h1 id="start-heading" className={styles.display}>
                    Start a project
                  </h1>
                  <div className={styles.startButtons}>
                    <Button id="home-new-project" variant="primary" onClick={() => setDialogOpen(true)} aria-keyshortcuts="Control+N">
                      New project
                    </Button>
                    <Button onClick={() => projectInput.current?.click()} aria-keyshortcuts="Control+O">
                      Open project
                    </Button>
                  </div>
                </div>
                <div className={styles.startRight}>
                  <div className={styles.caption}>
                    <p className={styles.captionTitle}>Drop videos here</p>
                    <p className={styles.captionText}>Several files become one project.</p>
                    <Button compact onClick={() => mediaInput.current?.click()}>
                      Choose files…
                    </Button>
                  </div>
                  <Prints />
                </div>
              </section>

              {(busy || errorText || removed) && (
                <div className={styles.statusRow}>
                  {busy && (
                    <p role="status" className={styles.busy}>
                      {busy}
                    </p>
                  )}
                  {errorText && (
                    <div role="alert" className={`${styles.error} selectable`}>
                      <CircleAlert size={16} aria-hidden />
                      <span>
                        {errorText}
                        {remedy && <> {remedy}</>}
                      </span>
                      <IconButton
                        label="Dismiss message"
                        className={styles.dismiss}
                        onClick={() => {
                          setNotice(null);
                          api.setState({ homeError: null });
                        }}
                      >
                        <X size={14} aria-hidden />
                      </IconButton>
                    </div>
                  )}
                  {removed && (
                    <div role="status" className={styles.undo}>
                      <span>Removed “{removed.name}” from Recent. The file wasn't touched.</span>
                      <Button compact variant="quiet" onClick={() => void undoRemove()}>
                        Undo
                      </Button>
                    </div>
                  )}
                </div>
              )}

              <section className={styles.recent} aria-labelledby="recent-heading" inert={!!busy} data-busy={busy ? "" : undefined}>
                <div className={styles.recentHeader}>
                  <h2 id="recent-heading" className={styles.heading}>
                    Recent
                  </h2>
                  <span className={styles.muted}>Videos › Tomada projects</span>
                </div>
                {recents.length === 0 ? (
                  <div className={styles.empty}>
                    <p className={styles.captionTitle}>No projects yet</p>
                    <p className={styles.captionText}>
                      Drop a few videos anywhere in this window and they become your first project. Or choose New project to start empty. Projects you open show up here.
                    </p>
                  </div>
                ) : visible.length === 0 ? (
                  <div className={styles.empty}>
                    <p className={styles.captionText}>No projects match “{query.trim()}”.</p>
                    <Button compact onClick={() => setQuery("")}>
                      Clear search
                    </Button>
                  </div>
                ) : (
                  <ul className={styles.grid} aria-label="Recent projects">
                    {visible.map((r) => (
                      <RecentCard
                        key={r.id}
                        recent={r}
                        showFolder={sharedNames.has(r.name.toLowerCase())}
                        demo={mode === "demo"}
                        onOpen={() => void api.getState().openProject(r.id)}
                        onRemove={() => void remove(r)}
                        onLocate={() => {
                          if (mode === "demo") setNotice(`Locating ${r.name}.toma needs the Tomada engine. Not available in demo mode.`);
                          else projectInput.current?.click();
                        }}
                      />
                    ))}
                  </ul>
                )}
              </section>
            </>
          )}
        </OverlayScroll>
      </div>

      <input
        ref={mediaInput}
        type="file"
        multiple
        accept="video/*,audio/*,image/*"
        hidden
        data-testid="home-media-input"
        onChange={(e) => {
          const files = Array.from(e.currentTarget.files ?? []);
          e.currentTarget.value = "";
          startFromFiles(files);
        }}
      />
      <input
        ref={projectInput}
        type="file"
        accept=".toma"
        hidden
        data-testid="home-project-input"
        onChange={(e) => {
          const file = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          if (file) openTomaFile(file);
        }}
      />

      {dialogOpen && (
        <NewProjectDialog
          folder={defaultFolder}
          demo={mode === "demo"}
          onCreate={(name) => api.getState().createProject(name, defaultFolder)}
          onClose={() => {
            setDialogOpen(false);
            document.getElementById("home-new-project")?.focus();
          }}
        />
      )}
    </div>
  );
}

function Mark() {
  return (
    <svg width="28" height="24" viewBox="0 0 28 24" aria-hidden className={styles.mark}>
      <path d="M8 2h7L8 22H1z" />
      <path d="M19 2h7l-7 20h-7z" />
    </svg>
  );
}

function Prints({ backing = false }: { backing?: boolean }) {
  return (
    <div className={[styles.prints, backing && styles.printsBacking].filter(Boolean).join(" ")} aria-hidden>
      {PRINTS.map((src, i) => (
        <div key={src} className={styles.print} data-index={i}>
          <PrintImage src={src} />
        </div>
      ))}
    </div>
  );
}

function PrintImage({ src }: { src: string }) {
  const [broken, setBroken] = useState(false);
  return <div className={styles.printInset}>{!broken && <img src={src} alt="" draggable={false} onError={() => setBroken(true)} />}</div>;
}

function DropState({ verdict }: { verdict: DragVerdict }) {
  return (
    <div className={styles.dropState} role="status" aria-live="assertive">
      <Prints backing />
      {verdict.kind === "invalid" ? (
        <>
          <p className={styles.heading}>{verdict.message}</p>
          <p className={styles.muted}>Press Esc to cancel.</p>
        </>
      ) : verdict.kind === "project" ? (
        <>
          <p className={styles.heading}>Drop to open this project</p>
          <p className={styles.muted}>Press Esc to cancel.</p>
        </>
      ) : (
        <>
          <p className={styles.heading}>
            Drop {verdict.count} {verdict.noun} to start a project
          </p>
          {verdict.names.length > 0 && (
            <OverlayScroll as="ul" className={styles.dropList}>
              {verdict.names.map((n, i) => (
                <li key={`${n}-${i}`}>{n}</li>
              ))}
            </OverlayScroll>
          )}
          <p className={styles.muted}>
            {verdict.hasVideo ? "The first video opens in the viewer. " : ""}Press Esc to cancel.
          </p>
        </>
      )}
    </div>
  );
}

function RecentCard({
  recent,
  showFolder,
  demo,
  onOpen,
  onRemove,
  onLocate,
}: {
  recent: RecentProject;
  showFolder: boolean;
  demo: boolean;
  onOpen: () => void;
  onRemove: () => void;
  onLocate: () => void;
}) {
  const [menuOpen, setMenuOpen] = useState(false);
  // A project found in the workspace but not opened this session has no time or length yet.
  const when = recent.openedAt > 0 ? relativeDay(recent.openedAt) : "In workspace";
  const length = recent.fps > 0 ? ` · ${formatDuration(recent.duration, recent.fps)}` : "";
  const meta = `${when}${length}${showFolder ? ` · ${recent.folder}` : ""}`;
  const onKey = (e: ReactKeyboardEvent) => {
    if (e.key === "F10" && e.shiftKey) {
      e.preventDefault();
      setMenuOpen(true);
    }
  };
  const close = useCallback(() => setMenuOpen(false), []);
  const revealReason = demo ? "Reveal in folder needs the Tomada desktop app. Not available in demo mode." : "Reveal in folder isn't connected yet.";

  return (
    <li className={styles.card} data-missing={recent.missing || undefined}>
      <button type="button" className={styles.cardMain} onClick={recent.missing ? onLocate : onOpen} onKeyDown={onKey} title={recent.path} aria-label={recent.missing ? `Locate ${recent.name}` : undefined}>
        <div className={styles.still}>
          {recent.thumbnailUrl && <StillImage src={recent.thumbnailUrl} />}
          {recent.missing && (
            <span className={styles.missingBadge}>
              <TriangleAlert size={14} aria-hidden /> Can't find the project file
            </span>
          )}
        </div>
        <span className={styles.cardName}>{recent.name}</span>
        <span className={styles.cardMeta}>
          {recent.missing ? (
            <>
              Not at {recent.folder} any more. <span className={styles.locate}>Locate…</span>
            </>
          ) : (
            meta
          )}
        </span>
      </button>
      <div className={styles.cardMenu}>
        <Popover
          open={menuOpen}
          onClose={close}
          placement="below"
          align="end"
          label={`${recent.name} options`}
          trigger={
            <IconButton label={`More for ${recent.name}`} aria-haspopup="dialog" aria-expanded={menuOpen} data-popover-trigger onClick={() => setMenuOpen((o) => !o)} onKeyDown={onKey} className={styles.menuButton}>
              <Ellipsis size={16} aria-hidden />
            </IconButton>
          }
        >
          <div className={styles.menu}>
            <button type="button" className={styles.menuItem} disabled title={revealReason} aria-describedby={`reveal-${recent.id}`}>
              Reveal in folder
            </button>
            <span id={`reveal-${recent.id}`} className={styles.menuNote}>
              {revealReason}
            </span>
            <button
              type="button"
              className={styles.menuItem}
              onClick={() => {
                setMenuOpen(false);
                onRemove();
              }}
            >
              Remove from recent
            </button>
          </div>
        </Popover>
      </div>
    </li>
  );
}

function StillImage({ src }: { src: string }) {
  const [broken, setBroken] = useState(false);
  return broken ? null : <img src={src} alt="" draggable={false} onError={() => setBroken(true)} />;
}

function SettingsButton() {
  const [open, setOpen] = useState(false);
  const theme = useEditor((s) => s.theme);
  const setTheme = useSwitchTheme();
  const close = useCallback(() => setOpen(false), []);
  const options: { value: Theme; label: string }[] = [
    { value: "light", label: "Light" },
    { value: "dark", label: "Dark" },
    { value: "system", label: "System" },
  ];
  return (
    <Popover
      open={open}
      onClose={close}
      placement="below"
      align="end"
      label="Settings"
      trigger={
        <IconButton label="Settings" aria-haspopup="dialog" aria-expanded={open} data-popover-trigger onClick={() => setOpen((o) => !o)}>
          <Settings size={18} aria-hidden />
        </IconButton>
      }
    >
      <fieldset className={styles.settings}>
        <legend>Theme</legend>
        {options.map((o) => (
          <label key={o.value} className={styles.radio}>
            <input type="radio" name="theme" value={o.value} checked={theme === o.value} onChange={() => setTheme(o.value)} />
            {o.label}
          </label>
        ))}
      </fieldset>
    </Popover>
  );
}
