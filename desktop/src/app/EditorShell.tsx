import { useEffect } from "react";
import { ArrowLeft, Check, CircleAlert, FlaskConical, Moon, PanelRightClose, PanelRightOpen, Sun } from "lucide-react";
import { Button, IconButton } from "../components/Button";
import { useEditor, useEditorApi } from "../state/store";
import { ToolRail } from "../features/media/ToolRail";
import { MediaPanel } from "../features/media/MediaPanel";
import { Viewer } from "../features/viewer/Viewer";
import { Timeline } from "../features/timeline/Timeline";
import { AgentHeaderActions, AgentPanel } from "../features/agent/AgentPanel";
import { PropertiesPanel } from "../features/properties/PropertiesPanel";
import styles from "./EditorShell.module.css";
import { isPlaySpace } from "./spaceKey";

const isTyping = (el: EventTarget | null) =>
  el instanceof HTMLElement && (el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName));

export function EditorShell() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project);
  const saveState = useEditor((s) => s.saveState);
  const mode = useEditor((s) => s.client.mode);
  const dockTab = useEditor((s) => s.dockTab);
  const dockCollapsed = useEditor((s) => s.dockCollapsed);
  const theme = useEditor((s) => s.theme);
  const toast = useEditor((s) => s.toast);
  const railTool = useEditor((s) => s.railTool);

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
  const dark = theme === "dark" || (theme === "system" && window.matchMedia?.("(prefers-color-scheme: dark)").matches);

  return (
    <div className={[styles.window, dockCollapsed && styles.dockCollapsed, railTool !== "media" && styles.mediaHidden].filter(Boolean).join(" ")}>
      <header className={styles.top}>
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
        <span className={styles.spacer} />
        {mode === "demo" && (
          <span className={styles.demo} title="Fixture data in the browser. Edits stay in memory, no agent is connected and nothing is exported.">
            <FlaskConical size={14} aria-hidden /> Demo mode
          </span>
        )}
        <IconButton label={dark ? "Use light theme" : "Use dark theme"} onClick={() => s.setTheme(dark ? "light" : "dark")}>
          {dark ? <Sun size={18} /> : <Moon size={18} />}
        </IconButton>
        <Button variant="primary" compact disabled={mode === "demo"} title={mode === "demo" ? "Export needs the Tomada engine. Not available in demo mode." : "Export"}>
          Export
        </Button>
      </header>

      <nav className={styles.rail} aria-label="Tools">
        <ToolRail />
      </nav>
      {railTool === "media" && (
        <section className={styles.media} aria-label="Media">
          <MediaPanel />
        </section>
      )}
      <section className={styles.viewer} aria-label="Viewer">
        <Viewer />
      </section>
      <section className={styles.timeline} aria-label="Timeline">
        <Timeline />
      </section>

      {!dockCollapsed ? (
        <aside className={styles.dock} aria-label="Agent and properties">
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
              <IconButton label="Collapse right panel" onClick={() => s.setDockCollapsed(true)}>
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
      ) : (
        <IconButton className={styles.reopen} label="Open right panel" onClick={() => s.setDockCollapsed(false)}>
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
