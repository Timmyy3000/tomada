import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from "react";
import { CircleAlert, Ellipsis, Search, Settings, TriangleAlert, X } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { DemoBadge } from "../../components/DemoBadge";
import { Popover } from "../../components/Popover";
import { WindowControls } from "../../components/WindowControls";
import { formatDuration } from "../../domain/time";
import type { RecentProject } from "../../domain/types";
import { useEditor, useEditorApi, type Toast } from "../../state/store";
import { ProgressText, useWork, WorkBar } from "../../app/ActionStatus";
import { ProjectSettingsDialog } from "./ProjectSettingsDialog";
import { draftOf, newSettings } from "./projectSettings";
import { classifyDrag, classifyFiles, relativeDay, type DragVerdict } from "./homeLogic";
import { kindOf } from "../../adapter/probe";
import { listenFileDrops } from "../../adapter/host/fileDrop";
import { isElsewhere } from "../../adapter/projects";
import styles from "./Home.module.css";
import { OverlayScroll } from "../../components/OverlayScroll";

const PRINTS = ["/demo/street.jpg", "/demo/product.jpg", "/demo/interview.jpg"];

const DEMO_OPEN = "Opening .toma files needs the Tomada engine. Demo mode can only open projects listed under Recent.";

const NO_REVEAL = "Reveal in folder needs the Tomada desktop app. Not available in demo mode.";

export function Home() {
  const api = useEditorApi();
  const recents = useEditor((s) => s.recents);
  const busy = useEditor((s) => s.busy);
  const homeError = useEditor((s) => s.homeError);
  // A video export or project copy going on behind Home, or how it ended (20); other statuses are the editor's.
  const work = useEditor((s) => (s.toast?.startedAt !== undefined || s.toast?.outcome ? s.toast : null));
  const mode = useEditor((s) => s.client.mode);
  const defaultFolder = useEditor((s) => s.client.defaultFolder);
  const canReveal = useEditor((s) => !!s.client.revealPath);

  const [query, setQuery] = useState("");
  const [dialogOpen, setDialogOpen] = useState(false);
  const [notice, setNotice] = useState<ReactNode>(null);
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
      setNotice(DEMO_OPEN);
    },
    [api],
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
  const openPath = useCallback(
    (path: string) => {
      const { client, recents } = api.getState();
      setNotice(null);
      api.setState({ homeError: null });
      // The project's own card first: the same file, however its path is written.
      const same = (x: string) => x.replace(/\\/g, "/").toLowerCase();
      const known = recents.find((r) => same(r.path) === same(path) && !r.missing);
      if (known) return void api.getState().openProject(known.id);
      if (!client.projectAt) return setNotice(DEMO_OPEN);
      const id = client.projectAt(path);
      if (id !== null) return void api.getState().openProject(id);
      const showFolder = () => void client.showWorkspace?.().catch(() => setNotice(`The folder didn't open. It's ${client.defaultFolder}.`));
      setNotice(
        <>
          {path.split(/[\\/]/).pop()} is outside your Tomada workspace, so Tomada can't open it. Move its folder, with the media in it, into {client.defaultFolder}, then open it from there.{" "}
          <Button compact onClick={showFolder}>
            Show folder
          </Button>
        </>,
      );
    },
    [api],
  );

  const startFromPaths = useCallback(
    (paths: string[]) => {
      const named = paths.map((path) => ({ path, name: path.split(/[\\/]/).pop() ?? path, type: "" }));
      setNotice(null);
      const verdict = classifyFiles(named);
      if (verdict.kind === "invalid") return setNotice(verdict.message);
      if (verdict.kind === "media") return void api.getState().createFromPaths(named.filter((f) => kindOf(f)).map((f) => f.path));
      openPath(paths[0]!);
    },
    [api, openPath],
  );

  /** One dialog at a time, and none while a project opens. Without a native picker (demo), the browser's input. */
  const picking = useRef(false);
  const pick = useCallback(
    async (native: (() => Promise<void>) | null, input: HTMLInputElement | null) => {
      if (!native) return input?.click();
      if (picking.current || api.getState().busy) return;
      picking.current = true;
      try {
        await native();
      } catch (e) {
        setNotice(`The file dialog didn't open. ${e instanceof Error ? e.message : String(e)}`);
      } finally {
        picking.current = false;
      }
    },
    [api],
  );
  const chooseProject = useCallback(() => {
    const { client } = api.getState();
    const native = async () => {
      let path: string | null;
      try {
        path = await client.pickProjectPath!();
      } catch (e) {
        return setNotice(e instanceof Error ? e.message : String(e)); // picked, and why it can't be opened
      }
      if (path) openPath(path);
    };
    void pick(client.pickProjectPath ? native : null, projectInput.current);
  }, [api, pick, openPath]);
  const chooseMedia = useCallback(() => {
    const { client } = api.getState();
    const native = async () => {
      const paths = await client.pickMediaPaths!();
      if (paths.length) startFromPaths(paths);
    };
    void pick(client.pickMediaPaths ? native : null, mediaInput.current);
  }, [api, pick, startFromPaths]);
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

  // File → Open project… (or Ctrl+O) in the editor comes here with the file chosen, or to ask for it (the demo).
  useEffect(() => {
    const { homeIntent } = api.getState();
    if (!homeIntent) return;
    api.setState({ homeIntent: null });
    if (homeIntent === "open") chooseProject();
    else openPath(homeIntent.path);
  }, [api, chooseProject, openPath]);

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
        chooseProject();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [dialogOpen, chooseProject]);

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
  const remedy = notice ? null : homeError && /any more|couldn't be found/.test(homeError) ? "Use Locate… on its card, or remove it from Recent." : homeError && !/newer Tomada|can't read/.test(homeError) ? "Try again, or choose different files." : null;

  return (
    <div className={styles.page}>
      <header className={styles.top} data-tauri-drag-region>
        <div className={styles.wordmark} role="img" aria-label="Tomada" data-tauri-drag-region="deep">
          <Wordmark />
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
                    <Button onClick={chooseProject} aria-keyshortcuts="Control+O">
                      Open project
                    </Button>
                  </div>
                </div>
                <div className={styles.startRight}>
                  <div className={styles.caption}>
                    <p className={styles.captionTitle}>Drop videos here</p>
                    <p className={styles.captionText}>Several files become one project.</p>
                    <Button compact onClick={chooseMedia}>
                      Choose files…
                    </Button>
                  </div>
                  <Prints />
                </div>
              </section>

              {(busy || errorText || removed || work) && (
                <div className={styles.statusRow}>
                  {work && <WorkStatus toast={work} />}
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
                  <span className={styles.muted}>{mode === "demo" ? "Videos › Tomada projects" : defaultFolder}</span>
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
                        showFolder={sharedNames.has(r.name.toLowerCase()) || isElsewhere(r.id)}
                        onOpen={() => void api.getState().openProject(r.id)}
                        onRemove={() => void remove(r)}
                        onReveal={
                          canReveal
                            ? () => {
                                api.setState({ homeError: null });
                                setNotice(null);
                                void api.getState().client.revealPath?.(r.path).catch(() => setNotice(`Windows couldn't show ${r.name}. It may have been moved or deleted.`));
                              }
                            : undefined
                        }
                        onLocate={() => {
                          if (mode === "demo") setNotice(`Locating ${r.name}.toma needs the Tomada engine. Not available in demo mode.`);
                          else chooseProject();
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
        <ProjectSettingsDialog
          mode="new"
          initial={draftOf("Untitled project")}
          onSubmit={(d) => api.getState().createProject(d.name, defaultFolder, newSettings(d))}
          onClose={() => {
            setDialogOpen(false);
            document.getElementById("home-new-project")?.focus();
          }}
        />
      )}
    </div>
  );
}

/** UX outlined wordmark (brand/wordmark-*.svg, 114 x 28): mark in accent, text in text colour, so custom palettes follow. */
function Wordmark() {
  return (
    <svg width="114" height="28" viewBox="0 0 114 28" aria-hidden className={styles.wordmarkSvg}>
      <g transform="translate(0 2)" fill="var(--color-accent)">
        <path d="M6 0H18L16.4375 5H13.53L10.0925 16H1Z" />
        <path d="M15 7H27L22 23H10Z" />
      </g>
      <g fill="var(--color-text)">
        <path transform="translate(36.0000 22.43) scale(0.011 -0.011)" d="M773 0Q666 -20 563.5 -17.5Q461 -15 380.0 20.5Q299 56 257 133Q220 203 218.0 276.0Q216 349 216 441V891H20V1080H216V1380H456V1080H773V891H456V455Q456 390 457.5 341.0Q459 292 478 261Q514 201 593.0 194.0Q672 187 773 202Z" />
        <path transform="translate(44.7260 22.43) scale(0.011 -0.011)" d="M617 -30Q455 -30 334.0 43.0Q213 116 146.5 244.5Q80 373 80 540Q80 710 148.0 838.0Q216 966 337.0 1038.0Q458 1110 617 1110Q780 1110 901.0 1037.0Q1022 964 1089.0 835.5Q1156 707 1156 540Q1156 372 1088.5 243.5Q1021 115 900.0 42.5Q779 -30 617 -30ZM617 196Q761 196 831.0 292.0Q901 388 901 540Q901 697 830.0 790.5Q759 884 617 884Q520 884 457.5 840.5Q395 797 365.0 719.5Q335 642 335 540Q335 383 406.5 289.5Q478 196 617 196Z" />
        <path transform="translate(57.5220 22.43) scale(0.011 -0.011)" d="M1437 0V656Q1437 767 1382.0 829.5Q1327 892 1233 892Q1175 892 1129.0 865.5Q1083 839 1056.0 787.5Q1029 736 1029 665V0H789V653Q789 766 734.0 829.0Q679 892 584 892Q492 892 436.5 829.0Q381 766 381 665V0H138V1080H351V963Q397 1021 466 1059Q554 1107 664 1107Q785 1107 867 1056Q939 1010 979 935Q1029 1014 1112 1059Q1200 1107 1308 1107Q1487 1107 1582.5 999.5Q1678 892 1678 717V0Z" />
        <path transform="translate(76.5000 22.43) scale(0.011 -0.011)" d="M442 -30Q325 -30 244.0 14.5Q163 59 121.5 133.0Q80 207 80 296Q80 374 106.0 436.5Q132 499 186.0 544.5Q240 590 326 619Q391 640 478.5 657.0Q566 674 669 689Q730 697 796 707Q789 792 747 836Q696 889 575 889Q502 889 434.0 855.0Q366 821 339 738L119 807Q159 944 271.5 1027.0Q384 1110 575 1110Q719 1110 828.5 1063.0Q938 1016 991 909Q1020 852 1026.0 792.5Q1032 733 1032 663V0H821V145Q760 66 686 25Q588 -30 442 -30ZM490 162Q572 162 630.0 191.0Q688 220 722.5 262.0Q757 304 769 341Q788 387 791 447Q792 482 793 509Q730 499 680 491Q602 478 546.0 466.5Q490 455 447 441Q405 426 376.0 406.0Q347 386 331.5 360.0Q316 334 316 299Q316 259 336.0 228.5Q356 198 394.5 180.0Q433 162 490 162Z" />
        <path transform="translate(88.3720 22.43) scale(0.011 -0.011)" d="M573 -30Q424 -30 313.0 45.0Q202 120 141.0 249.0Q80 378 80 540Q80 704 141.5 832.5Q203 961 316.0 1035.5Q429 1110 582 1110Q736 1110 841 1036Q846 1032 851 1028V1440H1094V0H881V79Q861 61 838 45Q731 -30 573 -30ZM610 186Q707 186 766.5 230.5Q826 275 853.5 355.0Q881 435 881 540Q881 646 853.5 725.5Q826 805 768.0 849.5Q710 894 618 894Q521 894 458.0 846.5Q395 799 365.0 718.5Q335 638 335 540Q335 441 364.5 360.5Q394 280 455.0 233.0Q516 186 610 186Z" />
        <path transform="translate(101.1460 22.43) scale(0.011 -0.011)" d="M442 -30Q325 -30 244.0 14.5Q163 59 121.5 133.0Q80 207 80 296Q80 374 106.0 436.5Q132 499 186.0 544.5Q240 590 326 619Q391 640 478.5 657.0Q566 674 669 689Q730 697 796 707Q789 792 747 836Q696 889 575 889Q502 889 434.0 855.0Q366 821 339 738L119 807Q159 944 271.5 1027.0Q384 1110 575 1110Q719 1110 828.5 1063.0Q938 1016 991 909Q1020 852 1026.0 792.5Q1032 733 1032 663V0H821V145Q760 66 686 25Q588 -30 442 -30ZM490 162Q572 162 630.0 191.0Q688 220 722.5 262.0Q757 304 769 341Q788 387 791 447Q792 482 793 509Q730 499 680 491Q602 478 546.0 466.5Q490 455 447 441Q405 426 376.0 406.0Q347 386 331.5 360.0Q316 334 316 299Q316 259 336.0 228.5Q356 198 394.5 180.0Q433 162 490 162Z" />
      </g>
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
  onOpen,
  onRemove,
  onReveal,
  onLocate,
}: {
  recent: RecentProject;
  showFolder: boolean;
  onOpen: () => void;
  onRemove: () => void;
  /** Absent: this client can't show files (demo). */
  onReveal?: (() => void) | undefined;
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
              Not at {recent.folder} right now. <span className={styles.locate}>Locate…</span>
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
            <button
              type="button"
              className={styles.menuItem}
              disabled={!onReveal}
              title={onReveal ? undefined : NO_REVEAL}
              aria-describedby={onReveal ? undefined : `reveal-${recent.id}`}
              onClick={() => {
                setMenuOpen(false);
                onReveal?.();
              }}
            >
              Reveal in folder
            </button>
            {!onReveal && (
              <span id={`reveal-${recent.id}`} className={styles.menuNote}>
                {NO_REVEAL}
              </span>
            )}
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

/** Home's gear: opens Settings (24), the same dialog as Edit → Settings… and Ctrl+,. */
function SettingsButton() {
  const open = useEditor((s) => s.settings !== null);
  const openSettings = useEditor((s) => s.openSettings);
  return (
    <IconButton label="Settings" aria-keyshortcuts="Control+Comma" aria-haspopup="dialog" aria-expanded={open} onClick={() => openSettings()}>
      <Settings size={18} aria-hidden />
    </IconButton>
  );
}

/** The export or copy running behind Home, with its percent and Cancel, or how it ended, until it's dismissed. */
function WorkStatus({ toast }: { toast: Toast }) {
  const api = useEditorApi();
  const { cancellable, progress, cancel, cancelTitle } = useWork();
  const failed = toast.outcome === "failed";
  return (
    <div className={failed ? `${styles.error} selectable` : styles.undo}>
      {failed && <CircleAlert size={16} aria-hidden />}
      <span key={toast.id} role={failed ? "alert" : "status"}>
        {toast.text}
      </span>
      {toast.outcome ? (
        <IconButton label="Dismiss status" className={styles.dismiss} onClick={() => api.getState().dismissToast()}>
          <X size={14} aria-hidden />
        </IconButton>
      ) : (
        <>
          {progress && <ProgressText progress={progress} />}
          {cancellable && (
            <Button compact variant="quiet" onClick={cancel} title={cancelTitle}>
              Cancel
            </Button>
          )}
          <WorkBar />
        </>
      )}
    </div>
  );
}
