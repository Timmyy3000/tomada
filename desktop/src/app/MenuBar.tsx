import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { Check } from "lucide-react";
import { devApp } from "../devApp";
import { ProjectSettingsDialog } from "../features/home/ProjectSettingsDialog";
import { draftOf, newSettings, patchOf, type SettingsDraft } from "../features/home/projectSettings";
import { spacedKey } from "../features/shortcuts/shortcuts";
import { timelineCommands, type TimelineCommand } from "../features/timeline/commands";
import { useEditor, useEditorApi } from "../state/store";
import { isVisible } from "./layout/model";
import { useLayout } from "./layout/store";
import type { PanelId } from "./layout/types";
import { isEditable } from "./spaceKey";
import styles from "./MenuBar.module.css";

type Item = { label: string; keys?: string; checked?: boolean; disabled?: boolean; run: () => unknown } | "separator";
type Menu = { label: string; items: Item[] };

const PANELS: [PanelId, string][] = [
  ["media", "Media"],
  ["agent", "Agent"],
  ["properties", "Properties"],
];
const ITEM = '[role^="menuitem"]:not(:disabled)';

/** "Ctrl+Shift+K" → "Control+Shift+K", for aria-keyshortcuts. */
const ariaKeys = (keys: string) => keys.replace(/\bCtrl\b/g, "Control");

/**
 * The editor's menu bar (24H–L): File, Edit, View, Help. Alt on its own focuses it (and leaves it again); arrows
 * move along the bar and through a menu, Enter or Space runs an item, Escape closes one level and then gives focus
 * back to where it was. Alt with another key or a click (nudges, Alt+drag) is left alone. Items run the same code
 * as their keys.
 */
export function MenuBar() {
  const api = useEditorApi();
  // Only what the menus show: the whole store changes every frame while playing.
  const canUndo = useEditor((st) => st.canUndo);
  const canRedo = useEditor((st) => st.canRedo);
  const railTool = useEditor((st) => st.railTool);
  const client = useEditor((st) => st.client);
  const s = api.getState();
  const layout = useLayout((l) => l.layout);
  const exportBlocked = useEditor((st) => st.unsupported("export"));
  const [open, setOpen] = useState<number | null>(null);
  const [newProject, setNewProject] = useState(false);
  /** File → Project settings…: the draft it opened with, or null when closed. */
  const [settings, setSettings] = useState<SettingsDraft | null>(null);
  const dialogReturn = useRef<Element | null>(null);
  const askNewProject = () => {
    dialogReturn.current = document.activeElement;
    setNewProject(true);
  };
  const askSettings = () => {
    const p = api.getState().project;
    if (!p) return;
    dialogReturn.current = document.activeElement;
    setSettings(draftOf(p.name, p.sequence));
  };
  const closeDialog = () => {
    setNewProject(false);
    setSettings(null);
    if (dialogReturn.current instanceof HTMLElement && dialogReturn.current.isConnected) dialogReturn.current.focus();
  };
  const barRef = useRef<HTMLDivElement>(null);
  const triggers = useRef<(HTMLButtonElement | null)[]>([]);
  const menuRef = useRef<HTMLDivElement>(null);
  const pending = useRef<"first" | "last" | "panel" | null>(null);
  /** Where focus was before Alt took it to the bar; it goes back there on Escape, Alt, or once an item runs. Only Alt sets it. */
  const returnTo = useRef<HTMLElement | null>(null);

  const shown = (p: PanelId) => isVisible(layout, p) && (p !== "media" || railTool === "media");
  const timeline = (c: TimelineCommand) => ({ disabled: !timelineCommands[c], run: () => timelineCommands[c]?.() });
  const menus: Menu[] = [
    {
      label: "File",
      items: [
        { label: "New project…", keys: "Ctrl+N", run: askNewProject },
        { label: "Open project…", keys: "Ctrl+O", run: () => void s.chooseProject() },
        "separator",
        { label: "Project settings…", run: askSettings },
        { label: "Export…", disabled: exportBlocked !== null, run: () => s.openExport() },
        "separator",
        { label: "Back to Home", run: () => s.goHome() },
      ],
    },
    {
      label: "Edit",
      items: [
        { label: "Undo", keys: "Ctrl+Z", disabled: !canUndo, run: () => s.undo() },
        { label: "Redo", keys: "Ctrl+Shift+Z", disabled: !canRedo, run: () => s.redo() },
        ...(s.client.bringBack ? [{ label: "Bring back what you undid", run: () => s.bringBack() }] : []),
        "separator",
        { label: "Split at playhead", keys: "Ctrl+K", ...timeline("split") },
        { label: "Split all eligible tracks", keys: "Ctrl+Shift+K", ...timeline("splitAll") },
        { label: "Trim start to playhead", keys: "Q", ...timeline("trimStart") },
        { label: "Trim end to playhead", keys: "W", ...timeline("trimEnd") },
        { label: "Ripple delete", keys: "Shift+Delete", ...timeline("rippleDelete") },
        "separator",
        { label: "Settings…", keys: "Ctrl+,", run: () => s.openSettings() },
      ],
    },
    {
      label: "View",
      items: [
        ...PANELS.map(([id, label]): Item => ({
          label,
          checked: shown(id),
          run: () => {
            const l = useLayout.getState();
            if (shown(id)) l.hidePanel(id);
            else {
              l.focusPanel(id);
              if (id === "media") api.getState().setRailTool("media");
            }
          },
        })),
        "separator",
        { label: "Fit timeline", keys: "\\", run: () => s.setZoom(1) },
        { label: "Reset layout", run: () => useLayout.getState().reset() },
      ],
    },
    { label: "Help", items: [
        { label: "Keyboard shortcuts", keys: "?", run: () => s.openShortcuts() },
        ...(devApp ? (["separator", { label: `Engine ${devApp.engine}`, disabled: true, run: () => {} }] satisfies Item[]) : []),
      ],
    },
  ];

  const inBar = (el: Element | null) => !!el && !!barRef.current?.contains(el);
  const restore = () => {
    const to = returnTo.current;
    returnTo.current = null;
    if (to?.isConnected && !inBar(to)) to.focus();
    else (document.activeElement as HTMLElement | null)?.blur();
  };
  const openMenu = (i: number, focus: "first" | "last" | "panel") => {
    triggers.current[i]?.focus(); // keep focus in the bar while the old menu unmounts
    pending.current = focus;
    setOpen(i);
  };
  const close = () => setOpen(null);

  useLayoutEffect(() => {
    const menu = menuRef.current;
    const want = pending.current;
    if (open === null || !menu || !want) return;
    pending.current = null;
    const items = [...menu.querySelectorAll<HTMLElement>(ITEM)];
    (want === "panel" ? menu : want === "first" ? items[0] : items.at(-1))?.focus();
  }, [open]);

  // Alt pressed and let go on its own enters the bar, or leaves it.
  useEffect(() => {
    let armed = false;
    const down = (e: globalThis.KeyboardEvent) => {
      armed = e.key === "Alt" && !e.repeat && !e.ctrlKey && !e.shiftKey && !e.metaKey;
    };
    const up = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Alt" || !armed) return;
      armed = false;
      e.preventDefault();
      if (document.querySelector('[aria-modal="true"]')) return;
      if (inBar(document.activeElement)) {
        close();
        restore();
        return;
      }
      returnTo.current = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null;
      document.documentElement.dataset.input = "keyboard";
      triggers.current[0]?.focus();
    };
    const disarm = () => {
      armed = false;
    };
    window.addEventListener("keydown", down, true);
    window.addEventListener("keyup", up, true);
    window.addEventListener("pointerdown", disarm, true);
    // Alt+scroll changes the timeline's rows: let go after it, it isn't on its own.
    window.addEventListener("wheel", disarm, { capture: true, passive: true });
    return () => {
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("keyup", up, true);
      window.removeEventListener("pointerdown", disarm, true);
      window.removeEventListener("wheel", disarm, true);
    };
  }, []);

  // Ctrl+N and Ctrl+O, as on Home.
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey || isEditable(e.target) || document.querySelector('[aria-modal="true"]')) return;
      const k = e.key.toLowerCase();
      if (k !== "n" && k !== "o") return;
      e.preventDefault();
      if (k === "n") askNewProject();
      else void api.getState().chooseProject();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [api]);

  // A click anywhere else closes the open menu.
  useEffect(() => {
    if (open === null) return;
    const onDown = (e: PointerEvent) => {
      if (!inBar(e.target as Element)) close();
    };
    document.addEventListener("pointerdown", onDown);
    return () => document.removeEventListener("pointerdown", onDown);
  }, [open]);

  const run = (item: Exclude<Item, "separator">) => {
    close();
    restore();
    void item.run();
  };

  const onBarKey = (e: KeyboardEvent<HTMLDivElement>) => {
    // Keys pressed in the bar or a menu are the menu's: the editor doesn't act on them behind it.
    e.stopPropagation();
    const n = menus.length;
    const at = triggers.current.findIndex((t) => t === document.activeElement);
    const inMenu = !!menuRef.current?.contains(document.activeElement);
    const current = inMenu ? open! : at;
    if (current < 0) return;
    const step = (d: number) => (current + d + n) % n;
    switch (e.key) {
      case "ArrowRight":
      case "ArrowLeft": {
        e.preventDefault();
        const next = step(e.key === "ArrowRight" ? 1 : -1);
        if (open !== null) openMenu(next, "first");
        else triggers.current[next]?.focus();
        return;
      }
      case "Home":
      case "End":
        if (inMenu) break;
        e.preventDefault();
        triggers.current[e.key === "Home" ? 0 : n - 1]?.focus();
        return;
      case "ArrowDown":
      case "ArrowUp":
        if (inMenu) break;
        e.preventDefault();
        openMenu(at, e.key === "ArrowDown" ? "first" : "last");
        return;
      case "Enter":
      case " ":
        if (inMenu) return; // the focused item's own click runs it
        e.preventDefault();
        openMenu(at, "first");
        return;
      case "Escape":
        e.preventDefault();
        if (open !== null) {
          close();
          triggers.current[current]?.focus();
        } else restore();
        return;
      case "Tab":
        // Shift+Tab from a later title, or its menu, goes back along the bar to the title before it (L17).
        if (e.shiftKey && current > 0) {
          e.preventDefault();
          close();
          triggers.current[current - 1]?.focus();
          return;
        }
        // Otherwise Tab leaves the bar as it would from its title: on to the next control, or from File back to the
        // control before the bar, nothing given back.
        triggers.current[current]?.focus();
        close();
        returnTo.current = null;
        return;
    }
    if (!inMenu || !["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
    e.preventDefault();
    const items = [...menuRef.current!.querySelectorAll<HTMLElement>(ITEM)];
    const i = items.indexOf(document.activeElement as HTMLElement);
    const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1 : e.key === "ArrowDown" ? (i + 1) % items.length : i <= 0 ? items.length - 1 : i - 1;
    items[next]?.focus();
  };

  return (
    <>
      <div
        ref={barRef}
        role="menubar"
        aria-label="Editor"
        className={styles.bar}
        onKeyDown={onBarKey}
        onBlur={(e) => {
          if (inBar(e.relatedTarget as Element | null)) return;
          close();
          returnTo.current = null;
        }}
      >
        {menus.map((menu, i) => (
          <div key={menu.label} className={styles.slot}>
            <button
              ref={(el) => {
                triggers.current[i] = el;
              }}
              type="button"
              role="menuitem"
              aria-haspopup="menu"
              aria-expanded={open === i}
              tabIndex={i === 0 ? 0 : -1}
              className={styles.trigger}
              onClick={() => (open === i ? close() : openMenu(i, "panel"))}
              onPointerEnter={() => open !== null && open !== i && openMenu(i, "panel")}
            >
              {menu.label}
            </button>
            {open === i && (
              <div ref={menuRef} role="menu" aria-label={menu.label} tabIndex={-1} className={styles.menu}>
                {menu.items.map((item, j) =>
                  item === "separator" ? (
                    <div key={j} role="separator" className={styles.separator} />
                  ) : (
                    <button
                      key={item.label}
                      type="button"
                      role={item.checked === undefined ? "menuitem" : "menuitemcheckbox"}
                      aria-checked={item.checked}
                      aria-keyshortcuts={item.keys && ariaKeys(item.keys)}
                      disabled={item.disabled}
                      tabIndex={-1}
                      className={styles.row}
                      onClick={() => run(item)}
                    >
                      <span className={styles.name}>{item.label}</span>
                      {item.keys && (
                        <span className={styles.keys} aria-hidden>
                          {spacedKey(item.keys)}
                        </span>
                      )}
                      {item.checked && <Check size={16} aria-hidden className={styles.check} />}
                    </button>
                  ),
                )}
              </div>
            )}
          </div>
        ))}
      </div>
      {newProject && (
        <ProjectSettingsDialog
          mode="new"
          initial={draftOf("Untitled project")}
          onSubmit={async (d) => {
            await api.getState().createProject(d.name, client.defaultFolder, newSettings(d));
            // The new project is open in this same editor, so nothing unmounts the dialog: close it here, and give
            // no focus back to a control of the project that was shown before.
            dialogReturn.current = null;
            setNewProject(false);
          }}
          onClose={closeDialog}
        />
      )}
      {settings && (
        <ProjectSettingsDialog
          mode="edit"
          initial={settings}
          onSubmit={async (d) => {
            await api.getState().saveSettings(patchOf(settings, d));
            closeDialog();
          }}
          onClose={closeDialog}
        />
      )}
    </>
  );
}
