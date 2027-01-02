import { AllowMedia } from "../features/media/AllowMedia";
import { PanelBoundary } from "./Failure";
import { ExportHost } from "../features/export/ExportDialog";
import { UpdateButton } from "../features/settings/UpdateButton";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { CircleAlert, History, PanelLeft, PanelRight, Redo2, Undo2 } from "lucide-react";
import { Button, IconButton } from "../components/Button";
import { DemoBadge } from "../components/DemoBadge";
import { Splitter } from "../components/Splitter";
import { WindowControls } from "../components/WindowControls";
import { ariaKeys, HISTORY_KEYS, isHistoryModifier, keyLabel } from "../platform";
import { fileOf, filmOf } from "../domain/versions";
import { useEditor, useEditorApi } from "../state/store";
import { ActionStatus, GivesWay } from "./ActionStatus";
import { HomeMark } from "./HomeMark";
import { RAIL_MEDIA_ID, ToolRail } from "../features/media/ToolRail";
import { Viewer } from "../features/viewer/Viewer";
import { Timeline } from "../features/timeline/Timeline";
import { ShortcutsHost } from "../features/shortcuts/ShortcutsSheet";
import styles from "./EditorShell.module.css";
import { isPlaySpace } from "./spaceKey";
import { HISTORY_BUTTON_ID, toggleHistory } from "./layout/commands";
import { isVisible } from "./layout/model";
import { useLayout } from "./layout/store";
import { LIMITS, type Column, type Layout, type ResizeTarget, type Side } from "./layout/types";
import { fitLayout } from "./layout/fit";
import { DockColumn, DockDragLayer, shownStacks } from "./layout/DockColumn";
import { PANEL_LABEL, PanelHosts } from "./layout/panels";
import { COLUMN_ID } from "./layout/ids";
import { DragGhost } from "./dnd/DragGhost";
import { routeFileDrag } from "./dnd/itemDrag";
import { listenFileDrops } from "../adapter/host/fileDrop";
import { watchExternalChanges } from "./externalChanges";

const REOPEN_ID = { left: "reopen-left", right: "reopen-right" } as const;
const holdsMedia = (column: Column) => column.stacks.some((s) => s.tabs.includes("media"));
import { ReviewKeys, ReviewPanel, ReviewRail, ReviewSwitch } from "../features/review/Review";
import { useNotes } from "../features/review/ReviewViewer";
import { useReview } from "../features/review/store";
import { ProjectMenu } from "./ProjectMenu";
import { VersionMenu } from "./VersionMenu";

function useWindowSize() {
  const [size, setSize] = useState(() => ({ width: window.innerWidth, height: window.innerHeight }));
  useEffect(() => {
    const onResize = () => setSize({ width: window.innerWidth, height: window.innerHeight });
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  return size;
}

/** Apply an in-progress drag to the stored layout without touching the store. */
function withPreview(layout: Layout, live: { target: ResizeTarget; px: number } | null): Layout {
  if (!live) return layout;
  if (live.target === "timeline") return { ...layout, timelineHeight: live.px };
  return { ...layout, [live.target]: { ...layout[live.target], width: live.px } };
}

const isTyping = (el: EventTarget | null) =>
  el instanceof HTMLElement && (el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName));

/** How far the video is. Two digits wide from the start, so the button never changes its width; 100 is when it is done. */
function Percent() {
  const percent = useEditor((s) => Math.min(99, Math.floor(s.exportProgress?.percent ?? 0)));
  return <span className={styles.percent}>{percent}%</span>;
}

export function EditorShell() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project);
  const saveState = useEditor((s) => s.saveState);
  const canUndo = useEditor((s) => s.canUndo);
  const canRedo = useEditor((s) => s.canRedo);
  const undoLabel = useEditor((s) => s.undoLabel);
  const exporting = useEditor((s) => s.exporting);
  /** The project it is of, which need not be the one on screen. */
  const exported = useEditor((s) => s.exportJob?.project);
  const copying = useEditor((s) => s.projectCopy?.status === "running");
  // Why Export is unavailable (demo mode), from the client.
  const exportBlocked = useEditor((s) => s.unsupported("export"));
  const mode = useEditor((s) => s.client.mode);
  const hasHistory = useEditor((s) => s.client.historyPage !== undefined);
  const layout = useLayout((s) => s.layout);
  const { resize, setCollapsed } = useLayout.getState();
  const win = useWindowSize();
  const [live, setLive] = useState<{ target: ResizeTarget; px: number } | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const timelineRef = useRef<HTMLElement>(null);
  // When a divider collapses its own panel, focus moves to the control that brings it back.
  const [focusRestore, setFocusRestore] = useState<Side | null>(null);

  useEffect(() => {
    if (!focusRestore) return;
    setFocusRestore(null);
    // The left column reopens from the rail's Media button only while it holds Media.
    const el =
      focusRestore === "left" && holdsMedia(useLayout.getState().layout.left)
        ? document.getElementById(RAIL_MEDIA_ID)
        : document.getElementById(REOPEN_ID[focusRestore]);
    el?.focus();
  }, [focusRestore]);

  // Engine mode: an agent's edits to this project appear without reopening it, pushed where the engine watches
  // the project and polled otherwise (app/externalChanges.ts).
  const projectId = project?.id;
  useNotes(projectId);
  const review = useReview((s) => s.on);
  const watches = useEditor((s) => s.client.changedElsewhere !== undefined);
  // A restarted engine has no watches: set the live refresh up again on the new one.
  const engineEpoch = useEditor((s) => s.engineEpoch);
  useEffect(() => {
    if (!projectId || !watches) return undefined;
    const { client } = api.getState();
    const subscribe = client.watchChanges && ((notify: () => void, ended: () => void) => client.watchChanges!(projectId, notify, ended));
    return watchExternalChanges(() => api.getState().syncExternal(), undefined, subscribe);
  }, [api, projectId, watches, engineEpoch]);

  // Desktop app: files dragged in from the OS come from Tauri with their paths (the page gets no HTML5 drop events
  // for them) and go to the Media panel or the timeline. Anywhere else, say where they go.
  useEffect(() => {
    if ((globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ === undefined) return;
    let unlisten: (() => void) | null = null;
    let gone = false;
    void listenFileDrops((e) => {
      const taken = routeFileDrag(e);
      if (e.type === "drop" && !taken) api.getState().notify("To import files, drop them on Media, or on the timeline to place them there.");
    })
      .then((stop) => {
        if (gone) stop();
        else unlisten = stop;
      })
      .catch((err: unknown) => console.warn("Tomada: file drops from the OS are unavailable:", err));
    return () => {
      gone = true;
      unlisten?.();
    };
  }, [api]);

  // Browser build: a file dropped outside the Media panel must not navigate the page away (losing the in-memory project).
  useEffect(() => {
    const block = (e: globalThis.DragEvent) => {
      // The Media panel handles its own file drops first; anywhere else, refuse visibly.
      if (!e.dataTransfer?.types.includes("Files") || e.defaultPrevented) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "none";
    };
    window.addEventListener("dragover", block);
    window.addEventListener("drop", block);
    return () => {
      window.removeEventListener("dragover", block);
      window.removeEventListener("drop", block);
    };
  }, []);

  // App-wide shortcuts. Feature panels handle their own focused keys.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isTyping(e.target)) return;
      const s = api.getState();
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "z") {
        e.preventDefault();
        void (e.shiftKey ? s.redo() : s.undo());
      } else if (mod && e.key.toLowerCase() === "y") {
        e.preventDefault();
        void s.redo();
      } else if (isHistoryModifier(e) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "h" && s.client.historyPage && s.project && s.screen === "editor") {
        e.preventDefault();
        if (!document.querySelector('[aria-modal="true"]')) toggleHistory();
      } else if (e.key === "Escape" && s.expanded) {
        s.setExpanded(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [api]);

  // Space plays and pauses wherever focus is, once per press. Capture phase, so the
  // focused control never sees it: a button would click on keyup, a slider would step,
  // the page would scroll. Text fields, IME composition and open menus keep their Space.
  useEffect(() => {
    const onDown = (e: KeyboardEvent) => {
      if (!isPlaySpace(e)) return;
      e.preventDefault();
      e.stopPropagation();
      if (!e.repeat) api.getState().togglePlay();
    };
    const onUp = (e: KeyboardEvent) => {
      if (!isPlaySpace(e)) return;
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener("keydown", onDown, true);
    window.addEventListener("keyup", onUp, true);
    return () => {
      window.removeEventListener("keydown", onDown, true);
      window.removeEventListener("keyup", onUp, true);
    };
  }, [api]);

  if (!project) return null;
  const s = api.getState();
  // A column shows when it is open and has a stack to show. In Review neither does: their panels wait in their hosts.
  const leftOpen = !review && shownStacks(layout.left).length > 0;
  const dockOpen = !review && shownStacks(layout.right).length > 0;
  // Dividers say what they resize: the one panel a single stack shows, or the column's panels.
  const dividerLabel = (side: Side) => {
    const shown = shownStacks(layout[side]);
    return shown.length === 1 ? `Resize ${PANEL_LABEL[layout[side].stacks[shown[0]!]!.active]} panel` : `Resize ${side} panels`;
  };
  const fit = fitLayout({ width: win.width, height: win.height, layout: withPreview(layout, live), leftVisible: leftOpen, rightVisible: dockOpen });
  const preview = (target: ResizeTarget) => (px: number | null) => setLive(px === null ? null : { target, px });
  const collapseAndRefocus = (side: Side) => {
    setCollapsed(side, true);
    setFocusRestore(side);
  };
  const sizes = {
    "--media-width": `${fit.left}px`,
    // Hidden Media drops its gutter too, so the viewer sits one gap from the rail.
    "--media-gutter": leftOpen ? "var(--space-8)" : "0px",
    "--dock-width": `${fit.right}px`,
    "--dock-gutter": dockOpen ? "var(--space-8)" : "0px",
    "--timeline-height": `${fit.timelineHeight}px`,
    "--timeline-max": `${fit.timelineMax}px`,
  } as CSSProperties;

  return (
    <PanelHosts>
      <div ref={rootRef} className={styles.window} style={sizes} data-resizing={live?.target} data-review={review || undefined}>
        <ReviewKeys />
        <header className={styles.top} data-tauri-drag-region>
          <div className={styles.topLeft} data-tauri-drag-region>
          <HomeMark onClick={() => s.goHome()} />
          <ProjectMenu />
          <VersionMenu />
          {!review && (
            <>
          <IconButton label="Undo" title={`${undoLabel ? `Undo ${undoLabel}` : "Undo"}  ${keyLabel("Ctrl+Z")}`} aria-keyshortcuts={ariaKeys("Ctrl+Z")} disabled={!canUndo} onClick={() => void api.getState().undo()}>
            <Undo2 size={17} />
          </IconButton>
          <IconButton label="Redo" title={`Redo  ${keyLabel("Ctrl+Shift+Z")}`} aria-keyshortcuts={ariaKeys("Ctrl+Shift+Z Ctrl+Y")} disabled={!canRedo} onClick={() => void api.getState().redo()}>
            <Redo2 size={17} />
          </IconButton>
          {hasHistory && (
            <IconButton id={HISTORY_BUTTON_ID} label="History" title={`History  ${keyLabel(HISTORY_KEYS)}`} aria-keyshortcuts={ariaKeys(HISTORY_KEYS)} aria-expanded={isVisible(layout, "history")} onClick={toggleHistory}>
              <History size={17} />
            </IconButton>
          )}
            </>
          )}
          {(!review || saveState.kind === "failed") && (
          <span className={styles.save} data-kind={saveState.kind} role="status" title={saveState.kind === "failed" ? saveState.message : undefined}>
            {(saveState.kind === "saved" || saveState.kind === "saving") && (
              <GivesWay whole>
                <span>{saveState.kind === "saved" ? "Saved" : "Saving…"}</span>
              </GivesWay>
            )}
            {saveState.kind === "unsaved" && mode === "demo" && "Not saved to disk"}
            {saveState.kind === "unsaved" && mode !== "demo" && "Unsaved changes"}
            {saveState.kind === "failed" && (
              <>
                <CircleAlert size={16} aria-hidden />
                <span className={styles.why}>{saveState.message}</span>
              </>
            )}
          </span>
          )}
          <ActionStatus />
          <span className={styles.spacer} data-tauri-drag-region />
          </div>
          <ReviewSwitch />
          <div className={styles.topRight} data-tauri-drag-region>
          <span className={styles.spacer} data-tauri-drag-region />
          {mode === "demo" && (
            <DemoBadge />
          )}
          <UpdateButton />
          <ShortcutsHost />
          <ExportHost />
          <AllowMedia />
          {!review && (["left", "right"] as const).map((side) => {
            const isOpen = side === "left" ? leftOpen : dockOpen;
            // Nothing docked there: nothing to open.
            if (!isOpen && layout[side].stacks.length === 0) return null;
            const Icon = side === "left" ? PanelLeft : PanelRight;
            return (
              <IconButton
                key={side}
                id={REOPEN_ID[side]}
                label={`${isOpen ? "Hide" : "Open"} ${side} panel`}
                aria-expanded={isOpen}
                aria-controls={COLUMN_ID[side]}
                className={styles.panelButton}
                onClick={() => setCollapsed(side, isOpen)}
              >
                <Icon size={17} />
              </IconButton>
            );
          })}
          {!review && <Button
            variant="primary"
            disabled={exportBlocked !== null}
            title={exportBlocked ?? (exporting ? (exported && exported.id !== filmOf(project.id) ? (fileOf(exported.id) === fileOf(project.id) ? "Exporting another version of this project." : `Exporting ${exported.name}.`) : `Exporting ${project.name} as it was when you pressed Export. Later edits won’t be included.`) : copying ? "Making an editable copy. Later edits won’t be included." : "Export a video or an editable copy of the project")}
            className={styles.export}
            onClick={() => s.openExport()}
          >
            {exporting ? (
              <>
                Exporting <Percent />
              </>
            ) : copying ? (
              "Exporting…"
            ) : (
              "Export"
            )}
          </Button>}
          <WindowControls className={styles.windowControls} />
          </div>
        </header>

        <nav className={styles.rail} aria-label="Tools">
          {review ? <ReviewRail /> : <ToolRail />}
        </nav>
        {/* Always mounted, so the panel keeps its state while collapsed or behind another rail tool. */}
        <section id={COLUMN_ID.left} className={styles.media} aria-label="Left panels" hidden={!leftOpen}>
          {!review && <DockColumn side="left" onCollapse={collapseAndRefocus} />}
        </section>
        {leftOpen && (
          <Splitter
            className={styles.splitLeft}
            orientation="vertical"
            label={dividerLabel("left")}
            value={fit.left}
            min={LIMITS.left.min}
            max={fit.leftMax}
            direction={1}
            onPreview={preview("left")}
            onCommit={(px) => resize("left", px)}
            onToggle={() => collapseAndRefocus("left")}
          />
        )}
        <section className={styles.viewer} aria-label="Viewer">
          <PanelBoundary name="The viewer" dark>
            <Viewer />
          </PanelBoundary>
        </section>
        {!review && <Splitter
          className={styles.splitTimeline}
          orientation="horizontal"
          label="Resize timeline"
          value={fit.timelineHeight}
          min={LIMITS.timeline.min}
          max={fit.timelineMax}
          direction={-1}
          onPreview={preview("timeline")}
          onCommit={(px) => resize("timeline", px)}
          onToggle={() => resize("timeline", null)}
        />}
        {!review && <section ref={timelineRef} className={styles.timeline} aria-label="Timeline" data-sized>
          <PanelBoundary name="The timeline">
            <Timeline />
          </PanelBoundary>
        </section>}
        {review && (
          <aside className={styles.review} aria-label="Review">
            <PanelBoundary name="Review">
              <ReviewPanel project={project} />
            </PanelBoundary>
          </aside>
        )}

        {dockOpen && (
          <Splitter
            className={styles.splitRight}
            orientation="vertical"
            label={dividerLabel("right")}
            value={fit.right}
            min={LIMITS.right.min}
            max={fit.rightMax}
            direction={-1}
            onPreview={preview("right")}
            onCommit={(px) => resize("right", px)}
            onToggle={() => collapseAndRefocus("right")}
          />
        )}
        {/* The dock stays mounted while collapsed, so the agent panel never remounts. */}
        {/* Panels live in stable hosts (PanelHosts), so collapsing or docking never remounts them. */}
        <aside id={COLUMN_ID.right} className={styles.dock} aria-label="Right panels" hidden={!dockOpen}>
          {!review && <DockColumn side="right" onCollapse={collapseAndRefocus} />}
        </aside>
        <DockDragLayer />
        <DragGhost />

      </div>
    </PanelHosts>
  );
}
