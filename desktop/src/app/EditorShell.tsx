import { useEffect, useRef, useState, type CSSProperties } from "react";
import { ArrowLeft, Check, CircleAlert, Moon, PanelRightClose, PanelRightOpen, Sun, Undo2 } from "lucide-react";
import { Button, IconButton } from "../components/Button";
import { DemoBadge } from "../components/DemoBadge";
import { Splitter } from "../components/Splitter";
import { WindowControls } from "../components/WindowControls";
import { useEditor, useEditorApi } from "../state/store";
import { resolvesDark, useSwitchTheme } from "./themeTransition";
import { MEDIA_PANEL_ID, RAIL_MEDIA_ID, ToolRail, useMediaOpen } from "../features/media/ToolRail";
import { MediaPanel } from "../features/media/MediaPanel";
import { Viewer } from "../features/viewer/Viewer";
import { Timeline } from "../features/timeline/Timeline";
import { AgentHeaderActions, AgentPanel } from "../features/agent/AgentPanel";
import { PropertiesPanel } from "../features/properties/PropertiesPanel";
import styles from "./EditorShell.module.css";
import { isPlaySpace } from "./spaceKey";
import { useLayout } from "./layout/store";
import { LIMITS, type Layout, type ResizeTarget, type Side } from "./layout/types";
import { fitLayout, SHELL } from "./layout/fit";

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

export function EditorShell() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project);
  const saveState = useEditor((s) => s.saveState);
  const canUndo = useEditor((s) => s.canUndo);
  const mode = useEditor((s) => s.client.mode);
  const dockTab = useEditor((s) => s.dockTab);
  const theme = useEditor((s) => s.theme);
  const toast = useEditor((s) => s.toast);
  const mediaOpen = useMediaOpen();
  const layout = useLayout((s) => s.layout);
  const { resize, setCollapsed } = useLayout.getState();
  const win = useWindowSize();
  const [live, setLive] = useState<{ target: ResizeTarget; px: number } | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const timelineRef = useRef<HTMLElement>(null);
  const [timelineAuto, setTimelineAuto] = useState(0);
  // When a divider collapses its own panel, focus moves to the control that brings it back.
  const [focusRestore, setFocusRestore] = useState<Side | null>(null);

  // The track-count height, so the timeline divider starts from what is on screen.
  useEffect(() => {
    const el = timelineRef.current;
    if (!el) return;
    const measure = () => setTimelineAuto(el.getBoundingClientRect().height);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [project !== null]);

  useEffect(() => {
    if (!focusRestore) return;
    setFocusRestore(null);
    const el = focusRestore === "right" ? rootRef.current?.querySelector<HTMLElement>('[aria-label="Open right panel"]') : document.getElementById(RAIL_MEDIA_ID);
    el?.focus();
  }, [focusRestore]);
  const switchTheme = useSwitchTheme();

  // A file dropped outside the Media panel must not navigate the webview away (losing the in-memory project).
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

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => api.getState().dismissToast(), 5000);
    return () => clearTimeout(t);
  }, [toast, api]);

  if (!project) return null;
  const s = api.getState();
  const dockOpen = !layout.right.collapsed;
  const fit = fitLayout({ width: win.width, height: win.height, layout: withPreview(layout, live), leftVisible: mediaOpen, rightVisible: dockOpen });
  const timelineValue = fit.timelineHeight ?? Math.round(Math.min(timelineAuto || SHELL.timelineFallback, fit.timelineMax));
  const preview = (target: ResizeTarget) => (px: number | null) => setLive(px === null ? null : { target, px });
  const collapseAndRefocus = (side: Side) => {
    setCollapsed(side, true);
    setFocusRestore(side);
  };
  const sizes = {
    "--media-width": `${fit.left}px`,
    // Hidden Media drops its gutter too, so the viewer sits one gap from the rail.
    "--media-gutter": mediaOpen ? "var(--space-8)" : "0px",
    "--dock-width": `${fit.right}px`,
    "--timeline-height": fit.timelineHeight === null ? "auto" : `${fit.timelineHeight}px`,
    "--timeline-max": `${fit.timelineMax}px`,
  } as CSSProperties;
  const dark = resolvesDark(theme);

  return (
    <div ref={rootRef} className={styles.window} style={sizes} data-resizing={live?.target}>
      <header className={styles.top} data-tauri-drag-region>
        <IconButton label="Back to projects" onClick={s.goHome} style={{ width: 40, height: 40 }}>
          <ArrowLeft size={20} />
        </IconButton>
        <h1 className={styles.title} style={{ margin: 0 }} title={project.path}>
          {project.name}
        </h1>
        <span className={styles.save} data-kind={saveState.kind} role="status">
          {saveState.kind === "saved" && (
            <>
              <Check size={16} aria-hidden /> Saved
            </>
          )}
          {saveState.kind === "saving" && "Saving…"}
          {saveState.kind === "unsaved" && mode === "demo" && "Not saved to disk"}
          {saveState.kind === "unsaved" && mode !== "demo" && "Unsaved changes"}
          {saveState.kind === "failed" && (
            <>
              <CircleAlert size={16} aria-hidden /> {saveState.message}
            </>
          )}
        </span>
        {/* Undo lives in the top bar (decision 0037), not the timeline toolbar. */}
        <IconButton label="Undo" title="Undo  Ctrl+Z" aria-keyshortcuts="Control+Z" disabled={!canUndo} onClick={() => void api.getState().undo()}>
          <Undo2 size={16} />
        </IconButton>
        <span className={styles.spacer} data-tauri-drag-region />
        {mode === "demo" && (
          <DemoBadge />
        )}
        <IconButton label={dark ? "Use light theme" : "Use dark theme"} onClick={() => switchTheme(dark ? "light" : "dark")}>
          {dark ? <Sun size={18} /> : <Moon size={18} />}
        </IconButton>
        <Button variant="primary" compact disabled={mode === "demo"} title={mode === "demo" ? "Export needs the Tomada engine. Not available in demo mode." : "Export"}>
          Export
        </Button>
        <WindowControls className={styles.windowControls} />
      </header>

      <nav className={styles.rail} aria-label="Tools">
        <ToolRail />
      </nav>
      {/* Always mounted, so the panel keeps its state while collapsed or behind another rail tool. */}
      <section id={MEDIA_PANEL_ID} className={styles.media} aria-label="Media" hidden={!mediaOpen}>
        <MediaPanel />
      </section>
      {mediaOpen && (
        <Splitter
          className={styles.splitLeft}
          orientation="vertical"
          label="Resize Media panel"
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
        <Viewer />
      </section>
      <Splitter
        className={styles.splitTimeline}
        orientation="horizontal"
        label="Resize timeline"
        value={timelineValue}
        min={LIMITS.timeline.min}
        max={fit.timelineMax}
        direction={-1}
        onPreview={preview("timeline")}
        onCommit={(px) => resize("timeline", px)}
        onToggle={() => resize("timeline", null)}
      />
      <section ref={timelineRef} className={styles.timeline} aria-label="Timeline" data-sized={fit.timelineHeight !== null || undefined}>
        <Timeline />
      </section>

      {dockOpen && (
        <Splitter
          className={styles.splitRight}
          orientation="vertical"
          label="Resize right panel"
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
      <aside className={styles.dock} aria-label="Agent and properties" hidden={!dockOpen}>
        <div className={styles.dockHeader}>
          <div className={styles.tabs} role="tablist" aria-label="Right panel">
            <button role="tab" id="tab-agent" aria-controls="panel-agent" aria-selected={dockTab === "agent"} className={styles.tab} onClick={() => s.setDockTab("agent")}>
              Agent
            </button>
            <button role="tab" id="tab-properties" aria-controls="panel-properties" aria-selected={dockTab === "properties"} className={styles.tab} onClick={() => s.setDockTab("properties")}>
              Properties
            </button>
          </div>
          <div className={styles.dockActions}>
            {dockTab === "agent" && <AgentHeaderActions />}
            <IconButton label="Collapse right panel" onClick={() => collapseAndRefocus("right")}>
              <PanelRightClose size={16} />
            </IconButton>
          </div>
        </div>
        {/* Both tab bodies stay mounted so the draft, scroll and popovers survive switching. */}
        <div className={styles.dockBody} role="tabpanel" id="panel-agent" aria-labelledby="tab-agent" hidden={dockTab !== "agent"}>
          <AgentPanel />
        </div>
        <div className={styles.dockBody} role="tabpanel" id="panel-properties" aria-labelledby="tab-properties" hidden={dockTab !== "properties"}>
          <PropertiesPanel />
        </div>
      </aside>
      {!dockOpen && (
        <IconButton className={styles.reopen} label="Open right panel" onClick={() => setCollapsed("right", false)}>
          <PanelRightOpen size={16} />
        </IconButton>
      )}

      {toast && (
        <div className={styles.toast} role="status" key={toast.id}>
          <span>{toast.text}</span>
          {toast.undoable && (
            <button type="button" onClick={() => void s.undo().then((done) => done && s.dismissToast())}>
              Undo <span className={styles.kbd}>Ctrl+Z</span>
            </button>
          )}
        </div>
      )}
    </div>
  );
}
