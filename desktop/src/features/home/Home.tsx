import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode, type RefObject } from "react";
import { Gear, useGearLabel } from "../settings/Gear";
import { UpdateButton } from "../settings/UpdateButton";
import { Check, CircleAlert, Clapperboard, Ellipsis, Film, FolderOpen, FolderSearch, ListX, LoaderCircle, Play, Plus, Search, Settings, TriangleAlert, Upload, X } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Chip } from "../../components/Chip";
import { Menu, MenuItem, MenuSeparator } from "../../components/Menu";
import { Notice } from "../../components/Notice";
import { TextField } from "../../components/TextField";
import { DemoBadge } from "../../components/DemoBadge";
import { Popover } from "../../components/Popover";
import { WindowControls } from "../../components/WindowControls";
import { formatDuration } from "../../domain/time";
import type { RecentProject } from "../../domain/types";
import { ariaKeys, SYSTEM } from "../../platform";
import { useEditor, useEditorApi, type Toast } from "../../state/store";
import { ProgressText, useWork, WorkBar } from "../../app/ActionStatus";
import { openChatSetup } from "../chat-setup/store";
import { HelpMenu } from "../help/HelpMenu";
import { ShortcutsHost } from "../shortcuts/ShortcutsSheet";
import { FirstStart, HOME_FIRST } from "./FirstStart";
import { SharingNotice } from "../sharing/SharingNotice";
import { ProjectSettingsDialog } from "./ProjectSettingsDialog";
import { draftOf, newSettings } from "./projectSettings";
import { classifyDrag, classifyFiles, lastUsed, matches, relativeDay, toldApart, type DragVerdict } from "./homeLogic";
import { kindOf } from "../../adapter/probe";
import { listenFileDrops } from "../../adapter/host/fileDrop";
import { isElsewhere } from "../../adapter/projects";
import styles from "./Home.module.css";
import { OverlayScroll } from "../../components/OverlayScroll";

const DEMO_OPEN = "Opening .toma files needs the Tomada engine. Demo mode can only open projects listed under Recent.";

const NO_REVEAL = "Show in folder needs the Tomada desktop app. Not available in demo mode.";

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
  const firstStart = useEditor((s) => s.firstStart);
  const agent = useEditor((s) => s.agentProviders.claude.connected || s.agentProviders.codex.connected);

  const [query, setQuery] = useState("");
  const [dialogOpen, setDialogOpen] = useState(false);
  const [notice, setNotice] = useState<ReactNode>(null);
  const [removed, setRemoved] = useState<RecentProject | null>(null);
  const [drag, setDrag] = useState<DragVerdict | null>(null);
  const mediaInput = useRef<HTMLInputElement>(null);
  const projectInput = useRef<HTMLInputElement>(null);

  const sorted = useMemo(() => [...recents].sort((a, b) => lastUsed(b) - lastUsed(a)), [recents]);
  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    return q ? sorted.filter((r) => matches(r, q)) : sorted;
  }, [sorted, query]);
  const apart = useMemo(() => toldApart(recents), [recents]);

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
      const showFolder = () => void client.showWorkspace?.().catch(() => setNotice(`The folder didn’t open. It’s ${client.defaultFolder}.`));
      setNotice(
        <>
          {path.split(/[\\/]/).pop()} is outside your Tomada workspace, so Tomada can’t open it. Move its folder, with the media in it, into {client.defaultFolder}, then open it from there.{" "}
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
        setNotice(`The file dialog didn’t open. ${e instanceof Error ? e.message : String(e)}`);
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
  const remedy = notice ? null : homeError && /any more|couldn[’']t be found/.test(homeError) ? "Use Locate file on it, or remove it from the list." : homeError && !/newer Tomada|can[’']t read/.test(homeError) ? "Try again, or choose different files." : null;

  const actions = {
    open: (r: RecentProject) => void api.getState().openProject(r.id),
    remove: (r: RecentProject) => void remove(r),
    reveal: canReveal
      ? (r: RecentProject) => {
          api.setState({ homeError: null });
          setNotice(null);
          void api.getState().client.revealPath?.(r.path).catch(() => setNotice(`${SYSTEM} couldn’t show ${r.name}. It may have been moved or deleted.`));
        }
      : undefined,
    locate: (r: RecentProject) => {
      if (mode === "demo") setNotice(`Locating ${r.name}.toma needs the Tomada engine. Not available in demo mode.`);
      else chooseProject();
    },
  };
  const placeOf = (r: RecentProject) => apart.get(r.id) ?? (isElsewhere(r.id) ? r.folder : "");
  const searching = query.trim() !== "";
  const [last, ...rest] = sorted;
  // While a project opens or is created, everything that would start another waits (dimmed, out of the tab order).
  const waiting = { inert: !!busy, "data-busy": busy ? "" : undefined };
  const cards = (list: RecentProject[]) =>
    list.length > 0 && (
      <ul className={styles.cards} aria-label="Recent projects">
        {list.map((r) => (
          <RecentCard key={r.id} recent={r} place={placeOf(r)} actions={actions} />
        ))}
      </ul>
    );

  return (
    <div className={styles.page}>
      <ShortcutsHost />
      <header className={styles.top} data-tauri-drag-region>
        <div className={styles.wordmark} role="img" aria-label="Tomada" data-tauri-drag-region="deep">
          <Wordmark />
        </div>
        <div className={styles.topRight} data-tauri-drag-region>
          {mode === "demo" && <DemoBadge detail="sample projects, nothing is saved" />}
          {!drag && recents.length > 0 && (
            <>
              <div className={styles.search}>
                <TextField
                  label="Search projects"
                  placeholder="Search projects"
                  icon={<Search size={15} />}
                  value={query}
                  onChange={(e) => setQuery(e.currentTarget.value)}
                  onClear={() => setQuery("")}
                />
              </div>
              <div className={styles.topActions} {...waiting}>
                <Button onClick={chooseProject} aria-keyshortcuts={ariaKeys("Ctrl+O")}>
                  Open project
                </Button>
                <Button id="home-new-project" onClick={() => setDialogOpen(true)} aria-keyshortcuts={ariaKeys("Ctrl+N")}>
                  <Plus size={15} aria-hidden />
                  New project
                </Button>
              </div>
            </>
          )}
          <UpdateButton />
          <span className={styles.gear}>
            <HelpMenu />
            <SettingsButton />
          </span>
        </div>
        <WindowControls className={styles.windowControls} />
      </header>

      {drag ? (
        <DropState verdict={drag} />
      ) : (
        <OverlayScroll as="main" wrapperClassName={styles.surfaceWrap} className={styles.surface}>
          {recents.length === 0 && firstStart ? (
            <FirstStart onChooseFiles={chooseMedia} waiting={waiting} />
          ) : recents.length === 0 ? (
            <section className={styles.empty} aria-labelledby="empty-heading" {...waiting}>
              <Clapperboard size={36} strokeWidth={1.3} aria-hidden />
              <h1 id="empty-heading" className={styles.title}>
                Drop videos to start
              </h1>
              <p>Several files become one project, ready to cut.</p>
              <div className={styles.emptyButtons}>
                <Button id={HOME_FIRST} variant="primary" onClick={chooseMedia}>
                  Choose files
                </Button>
                <Button id="home-new-project" onClick={() => setDialogOpen(true)} aria-keyshortcuts={ariaKeys("Ctrl+N")}>
                  New empty project
                </Button>
                <Button onClick={chooseProject} aria-keyshortcuts={ariaKeys("Ctrl+O")}>
                  Open project
                </Button>
              </div>
              {!agent && (
                <div className={styles.agent}>
                  <Button variant="quiet" onClick={() => openChatSetup()}>
                    Set up the chat
                  </Button>
                </div>
              )}
            </section>
          ) : searching ? (
            <section className={styles.recent} aria-labelledby="recent-heading" {...waiting}>
              {visible.length === 0 ? (
                <>
                  <h2 id="recent-heading" className={styles.heading}>
                    No projects match “{query.trim()}”.
                  </h2>
                  <Button className={styles.start} onClick={() => setQuery("")}>
                    Clear search
                  </Button>
                </>
              ) : (
                <>
                  <h2 id="recent-heading" className={`${styles.heading} ${styles.found}`} role="status">
                    {visible.length === 1 ? "1 project matches" : `${visible.length} projects match`}
                  </h2>
                  <div className={styles.grid}>{cards(visible)}</div>
                </>
              )}
            </section>
          ) : (
            <>
              <Hero key={last!.id} recent={last!} place={placeOf(last!)} actions={actions} waiting={waiting} />
              <section className={styles.recent} aria-labelledby="recent-heading" {...waiting}>
                <div className={styles.recentHeader}>
                  <h2 id="recent-heading" className={styles.heading}>
                    Recent
                  </h2>
                  <span>{mode === "demo" ? "Videos › Tomada projects" : defaultFolder}</span>
                </div>
                <div className={styles.grid}>
                  <div className={styles.drop}>
                    <div className={styles.dropBox}>
                      <Clapperboard size={22} strokeWidth={1.6} aria-hidden />
                      <Button onClick={chooseMedia}>Choose files</Button>
                    </div>
                    <p className={styles.cardName}>Start from videos</p>
                    <p className={styles.cardMeta}>Or drop them anywhere here</p>
                  </div>
                  {cards(rest)}
                </div>
              </section>
            </>
          )}
        </OverlayScroll>
      )}

      {/* Over what is above the band, or at the foot of the window without it. */}
      <div className={styles.foot}>
      {(busy || errorText || removed || work) && (
        <div className={styles.notices}>
          {work && <WorkStatus toast={work} />}
          {busy && <Notice role="status" icon={<LoaderCircle size={17} className={styles.spin} />} title={busy} />}
          {errorText && (
            <Notice
              role="alert"
              kind="danger"
              className="selectable"
              icon={<CircleAlert size={17} />}
              title={
                <>
                  {errorText}
                  {remedy && <> {remedy}</>}
                </>
              }
              actions={
                <IconButton
                  label="Dismiss message"
                  onClick={() => {
                    setNotice(null);
                    api.setState({ homeError: null });
                  }}
                >
                  <X size={15} aria-hidden />
                </IconButton>
              }
            />
          )}
          {removed && (
            <Notice
              role="status"
              icon={<ListX size={17} />}
              title={`Removed “${removed.name}” from the list`}
              actions={
                <Button variant="quiet" onClick={() => void undoRemove()}>
                  Undo
                </Button>
              }
            >
              <p>The file wasn’t touched.</p>
            </Notice>
          )}
        </div>
      )}
      </div>
      <SharingNotice />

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
          initial={draftOf("Untitled project")}
          onSubmit={(d, folder) => api.getState().createProject(d.name, folder, newSettings(d))}
          onClose={() => {
            setDialogOpen(false);
            document.getElementById("home-new-project")?.focus();
          }}
        />
      )}
    </div>
  );
}

/** The outlined wordmark (114 x 28), in the text colour. */
function Wordmark() {
  return (
    <svg width="114" height="28" viewBox="0 0 114 28" aria-hidden className={styles.wordmarkSvg}>
      <g transform="translate(0 2)" fill="currentColor">
        <path d="M6 0H18L16.4375 5H13.53L10.0925 16H1Z" />
        <path d="M15 7H27L22 23H10Z" />
      </g>
      <g fill="currentColor">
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

function DropState({ verdict }: { verdict: DragVerdict }) {
  return (
    <div className={styles.dropState} data-invalid={verdict.kind === "invalid" || undefined} role="status" aria-live="assertive">
      <Clapperboard size={36} strokeWidth={1.3} aria-hidden />
      {verdict.kind === "media" ? (
        <>
          <p className={styles.title}>
            Drop {verdict.count} {verdict.noun} to start a project
          </p>
          <p>{verdict.hasVideo ? "The first video opens in the viewer. " : ""}Press Esc to cancel.</p>
          {verdict.names.length > 0 && (
            <OverlayScroll as="ul" wrapperClassName={styles.chipsBox} className={styles.chips}>
              {verdict.names.map((n, i) => (
                <li key={`${n}-${i}`}>
                  <Chip quiet icon={<Film size={13} />}>
                    {n}
                  </Chip>
                </li>
              ))}
            </OverlayScroll>
          )}
        </>
      ) : (
        <>
          <p className={styles.title}>{verdict.kind === "project" ? "Drop to open this project" : verdict.message}</p>
          <p>Press Esc to cancel.</p>
        </>
      )}
    </div>
  );
}

type Actions = {
  open: (r: RecentProject) => void;
  remove: (r: RecentProject) => void;
  /** Absent: this client can't show files (demo). */
  reveal: ((r: RecentProject) => void) | undefined;
  locate: (r: RecentProject) => void;
};
type ProjectProps = { recent: RecentProject; /** Where it is, when that is to be said. */ place: string; actions: Actions };

/** Neither time is known where the file doesn't answer. */
const when = (r: RecentProject) => (lastUsed(r) > 0 ? relativeDay(lastUsed(r)) : "In workspace");
const lengthOf = (r: RecentProject) => (r.fps > 0 && r.duration > 0 ? formatDuration(r.duration, r.fps) : "");
const opened = (r: RecentProject) => (lastUsed(r) > 0 ? `${r.openedAt > 0 ? "Opened" : "Changed"} ${when(r).replace(/^(Today|Yesterday)$/, (d) => d.toLowerCase())}` : when(r));

/** A project's menu and its keys: the button, or Shift+F10 on the project. */
function useProjectMenu({ recent, actions }: { recent: RecentProject; actions: Actions }) {
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  const onKeyDown = (e: ReactKeyboardEvent) => {
    if (e.key === "F10" && e.shiftKey) {
      e.preventDefault();
      setOpen(true);
    }
  };
  const item = (run: () => void) => () => {
    setOpen(false);
    run();
  };
  const menu = (
    <Popover
      open={open}
      onClose={close}
      placement="below"
      align="end"
      label={`${recent.name} options`}
      trigger={
        <IconButton label={`More for ${recent.name}`} aria-haspopup="dialog" aria-expanded={open} data-popover-trigger onClick={() => setOpen((o) => !o)} onKeyDown={onKeyDown}>
          <Ellipsis size={17} aria-hidden />
        </IconButton>
      }
    >
      <Menu label={recent.name} className={styles.menu}>
        {recent.missing ? (
          <MenuItem icon={<FolderSearch size={16} />} onClick={item(() => actions.locate(recent))}>
            Locate file
          </MenuItem>
        ) : (
          <>
            <MenuItem icon={<Clapperboard size={16} />} keys="Enter" onClick={item(() => actions.open(recent))}>
              Open
            </MenuItem>
            <MenuItem icon={<FolderOpen size={16} />} reason={actions.reveal ? null : NO_REVEAL} onClick={item(() => actions.reveal?.(recent))}>
              Show in folder
            </MenuItem>
          </>
        )}
        <MenuSeparator />
        <MenuItem icon={<ListX size={16} />} onClick={item(() => actions.remove(recent))}>
          Remove from list
        </MenuItem>
      </Menu>
    </Popover>
  );
  return { menu, onKeyDown };
}

/** The project opened last, large. */
function Hero({ recent, place, actions, waiting }: ProjectProps & { waiting: { inert: boolean; "data-busy": string | undefined } }) {
  const { menu, onKeyDown } = useProjectMenu({ recent, actions });
  const openIt = () => (recent.missing ? actions.locate(recent) : actions.open(recent));
  return (
    <section className={styles.hero} aria-label="Last project" data-missing={recent.missing || undefined} {...waiting}>
      {/* The picture and the name open it too, for the pointer; the button beside them is the one in the tab order. */}
      <div className={styles.heroStill} onClick={openIt}>
        <Still recent={recent} size={40} />
      </div>
      <div className={styles.heroSide}>
        <h1 className={`${styles.title} ${styles.heroTitle}`} onClick={openIt}>
          {recent.name}
        </h1>
        <p>{[opened(recent), lengthOf(recent), recent.missing ? "" : place].filter(Boolean).join(" · ")}</p>
        {recent.missing && (
          <div className={styles.missing}>
            <p className={styles.warn}>
              <TriangleAlert size={16} aria-hidden /> Tomada can’t find the project file
            </p>
            <p>It was in {recent.folder}. It may have been moved or renamed, or its drive isn’t connected.</p>
          </div>
        )}
        <div className={styles.heroButtons}>
          {recent.missing ? (
            <>
              <Button variant="primary" aria-label={`Locate ${recent.name}`} title={recent.path} onClick={() => actions.locate(recent)} onKeyDown={onKeyDown}>
                <FolderSearch size={15} aria-hidden />
                Locate file
              </Button>
              <Button variant="quiet" onClick={() => actions.remove(recent)}>
                Remove from list
              </Button>
            </>
          ) : (
            <Button variant="primary" title={recent.path} onClick={() => actions.open(recent)} onKeyDown={onKeyDown}>
              <Play size={14} aria-hidden />
              Continue
            </Button>
          )}
          {/* A missing one shows both of its menu's lines already. */}
          {!recent.missing && menu}
        </div>
      </div>
    </section>
  );
}

function RecentCard({ recent, place, actions }: ProjectProps) {
  const { menu, onKeyDown } = useProjectMenu({ recent, actions });
  return (
    <li className={styles.card} data-missing={recent.missing || undefined}>
      <button
        type="button"
        className={styles.cardMain}
        onClick={() => (recent.missing ? actions.locate(recent) : actions.open(recent))}
        onKeyDown={onKeyDown}
        title={recent.path}
        aria-label={recent.missing ? `Locate ${recent.name}` : undefined}
      >
        <span className={styles.still}><Still recent={recent} size={22} /></span>
        <span className={styles.cardLine}>
          <span className={styles.cardName}>{recent.name}</span>
          <span>{lengthOf(recent)}</span>
        </span>
        <span className={styles.cardMeta}>{recent.missing ? "File not found. Locate" : place ? `${when(recent)} · ${place}` : when(recent)}</span>
      </button>
      <div className={styles.cardMenu}>{menu}</div>
    </li>
  );
}

const WITHOUT: Partial<Record<NonNullable<RecentProject["card"]>, string>> = { empty: "Empty project", unreadable: "Can’t be opened", newer: "Needs a newer Tomada", none: "No picture yet" };

/** A project's picture. Without one it says why, and while one is being made there is a film's sign. */
function Still({ recent, size }: { recent: RecentProject; size: number }) {
  const { thumbnailUrl: src, card } = recent;
  const [broken, setBroken] = useState<string>();
  const mark = useRef<HTMLSpanElement>(null);
  useLook(recent, mark);
  // An old picture is still its picture until there is a new one, but not of a film that is empty now, or can't be opened.
  const shown = src && src !== broken && (!card || card === "wanted" || card === "none");
  const Sign = card === "empty" ? Clapperboard : card === "unreadable" || card === "newer" ? CircleAlert : Film;
  return (
    <>
      <span ref={mark} hidden />
      {shown ? (
        <img src={src} alt="" draggable={false} onError={() => setBroken(src)} />
      ) : (
        <span className={styles.without}>
          <Sign size={size} strokeWidth={1.4} aria-hidden />
          {card && WITHOUT[card]}
        </span>
      )}
    </>
  );
}

/** Has a picture made of a project that has none, or an old one, while its card can be seen and nothing is being opened. */
function useLook(recent: RecentProject, mark: RefObject<HTMLSpanElement | null>) {
  const api = useEditorApi();
  const wanted = useEditor((s) => !s.busy) && recent.card === "wanted";
  const latest = useRef(recent);
  latest.current = recent;
  useEffect(() => {
    const el = mark.current?.parentElement;
    if (!wanted || !el) return;
    let stop = new AbortController();
    const seen = (now: boolean) => {
      stop.abort();
      stop = new AbortController();
      if (now) void api.getState().lookAtRecent(latest.current, stop.signal);
    };
    const io = typeof IntersectionObserver === "undefined" ? null : new IntersectionObserver((entries) => seen(entries.at(-1)!.isIntersecting));
    if (io) io.observe(el);
    else seen(true);
    return () => {
      io?.disconnect();
      stop.abort();
    };
  }, [api, wanted, recent.id, recent.modifiedAt, mark]);
}

/** Home's gear: opens Settings (24), the same dialog as Edit → Settings… and Ctrl+,. */
function SettingsButton() {
  const open = useEditor((s) => s.settings !== null);
  const openSettings = useEditor((s) => s.openSettings);
  return (
    <IconButton label={useGearLabel()} aria-keyshortcuts={ariaKeys("Ctrl+Comma")} aria-haspopup="dialog" aria-expanded={open} onClick={() => openSettings()}>
      <Gear>
        <Settings size={18} aria-hidden />
      </Gear>
    </IconButton>
  );
}

/** The export or copy running behind Home, with its percent and Cancel, or how it ended, until it's dismissed. */
function WorkStatus({ toast }: { toast: Toast }) {
  const api = useEditorApi();
  const { cancellable, progress, cancel, cancelTitle } = useWork();
  const failed = toast.outcome === "failed";
  return (
    <Notice
      {...(failed ? { kind: "danger" as const, className: "selectable" } : {})}
      icon={failed ? <CircleAlert size={17} /> : toast.outcome ? <Check size={17} /> : <Upload size={17} />}
      title={
        <span key={toast.id} role={failed ? "alert" : "status"}>
          {toast.text}
        </span>
      }
      actions={
        toast.outcome ? (
          <IconButton label="Dismiss status" onClick={() => api.getState().dismissToast()}>
            <X size={15} aria-hidden />
          </IconButton>
        ) : (
          cancellable && (
            <Button variant="quiet" onClick={cancel} title={cancelTitle}>
              Cancel
            </Button>
          )
        )
      }
    >
      {!toast.outcome && (
        <>
          {progress && <ProgressText progress={progress} />}
          <WorkBar />
        </>
      )}
    </Notice>
  );
}
