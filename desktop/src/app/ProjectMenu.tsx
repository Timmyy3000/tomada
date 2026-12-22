import { Fragment, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { Menu, MenuHeading, MenuItem, MenuSeparator, menuSurface } from "../components/Menu";
import { devApp } from "../devApp";
import { ProjectSettingsDialog } from "../features/home/ProjectSettingsDialog";
import { draftOf, newSettings, patchOf, type SettingsDraft } from "../features/home/projectSettings";
import { timelineCommands, type TimelineCommand } from "../features/timeline/commands";
import { useEditor, useEditorApi, type Theme } from "../state/store";
import { isVisible } from "./layout/model";
import { useLayout } from "./layout/store";
import type { PanelId } from "./layout/types";
import { isEditable } from "./spaceKey";
import { useSwitchTheme } from "./themeTransition";
import styles from "./ProjectMenu.module.css";

type Action = { label: string; keys?: string; checked?: boolean; radio?: boolean; danger?: boolean; disabled?: boolean; run: () => unknown };
type Item = Action | "separator" | { heading: string } | { label: "Edit" | "View"; items: Item[] };
type Sub = { label: "Edit" | "View"; top: number };

const PANELS: [PanelId, string][] = [
  ["media", "Media"],
  ["agent", "Agent"],
  ["properties", "Properties"],
];
const THEMES: [Theme, string][] = [
  ["light", "Light"],
  ["dark", "Dark"],
  ["system", "Follow system"],
];
const ITEM = '[role^="menuitem"]:not(:disabled)';

/**
 * The project's name, and under it the one menu of the editor: Home, projects, Export, Edit and View (each opening
 * beside it), shortcuts and Settings. Alt on its own opens it, and closes it again; arrows move through it, right opens
 * Edit or View and left closes it, Enter or Space runs an item, Escape closes one level, and focus goes back to where
 * it was. Alt with another key or a click (nudges, Alt+drag) is left alone. Items run the same code as their keys.
 */
export function ProjectMenu() {
  const api = useEditorApi();
  // Only what the menu shows: the whole store changes every frame while playing.
  const name = useEditor((st) => st.project?.name ?? "");
  const path = useEditor((st) => st.project?.path);
  const canUndo = useEditor((st) => st.canUndo);
  const canRedo = useEditor((st) => st.canRedo);
  const railTool = useEditor((st) => st.railTool);
  const theme = useEditor((st) => st.theme);
  const client = useEditor((st) => st.client);
  const switchTheme = useSwitchTheme();
  const s = api.getState();
  const layout = useLayout((l) => l.layout);
  const exportBlocked = useEditor((st) => st.unsupported("export"));
  const [open, setOpen] = useState(false);
  const [sub, setSub] = useState<Sub | null>(null);
  const [newProject, setNewProject] = useState(false);
  /** Project settings: the draft it opened with, or null when closed. */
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
  const rootRef = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const mainRef = useRef<HTMLDivElement>(null);
  const subRef = useRef<HTMLDivElement>(null);
  const fromEnd = useRef(false);
  /** Where focus was before Alt opened the menu; it goes back there on Escape, Alt, or once an item runs. Only Alt sets it. */
  const returnTo = useRef<HTMLElement | null>(null);

  const shown = (p: PanelId) => isVisible(layout, p) && (p !== "media" || railTool === "media");
  const timeline = (c: TimelineCommand) => ({ disabled: !timelineCommands[c], run: () => timelineCommands[c]?.() });
  const items: Item[] = [
    { label: "Back to Home", run: () => s.goHome() },
    "separator",
    { label: "New project", keys: "Ctrl+N", run: askNewProject },
    { label: "Open project", keys: "Ctrl+O", run: () => void s.chooseProject() },
    { label: "Project settings", run: askSettings },
    { label: "Export", disabled: exportBlocked !== null, run: () => s.openExport() },
    "separator",
    {
      label: "Edit",
      items: [
        { label: "Undo", keys: "Ctrl+Z", disabled: !canUndo, run: () => s.undo() },
        { label: "Redo", keys: "Ctrl+Shift+Z", disabled: !canRedo, run: () => s.redo() },
        ...(s.client.bringBack ? [{ label: "Bring back what you undid", run: () => s.bringBack() }] : []),
        "separator",
        { label: "Split at playhead", keys: "Ctrl+K", ...timeline("split") },
        { label: "Split every track", keys: "Ctrl+Shift+K", ...timeline("splitAll") },
        { label: "Trim start to playhead", keys: "Q", ...timeline("trimStart") },
        { label: "Trim end to playhead", keys: "W", ...timeline("trimEnd") },
        "separator",
        { label: "Delete, close the gap", keys: "Shift+Del", ...timeline("rippleDelete") },
        { label: "Delete", keys: "Del", danger: true, ...timeline("delete") },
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
        { label: "Expand viewer", keys: "F", run: () => s.setExpanded(true) },
        "separator",
        { heading: "Theme" },
        ...THEMES.map(([id, label]): Item => ({ label, radio: true, checked: theme === id, run: () => switchTheme(id) })),
        "separator",
        { label: "Reset layout", run: () => useLayout.getState().reset() },
      ],
    },
    "separator",
    { label: "Keyboard shortcuts", keys: "?", run: () => s.openShortcuts() },
    { label: "Settings", keys: "Ctrl+,", run: () => s.openSettings() },
    ...(devApp ? (["separator", { label: `Engine ${devApp.engine}`, disabled: true, run: () => {} }] satisfies Item[]) : []),
  ];
  const beside = items.find((i): i is Exclude<Item, Action | string | { heading: string }> => typeof i === "object" && "items" in i && i.label === sub?.label);

  const inside = (el: EventTarget | null) => el instanceof Node && !!rootRef.current?.contains(el);
  const restore = () => {
    const to = returnTo.current;
    returnTo.current = null;
    if (to?.isConnected && !inside(to)) to.focus();
    else (document.activeElement as HTMLElement | null)?.blur();
  };
  const close = () => {
    setOpen(false);
    setSub(null);
  };
  const show = (last = false) => {
    fromEnd.current = last;
    setOpen(true);
  };
  // Menu puts the focus on its first item by itself.
  useLayoutEffect(() => {
    if (open && fromEnd.current) [...mainRef.current!.querySelectorAll<HTMLElement>(ITEM)].at(-1)?.focus();
  }, [open]);

  const latest = useRef({ open, close, restore });
  latest.current = { open, close, restore };
  // Alt pressed and let go on its own opens the menu, or closes it.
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
      const now = latest.current;
      if (now.open || inside(document.activeElement)) {
        now.restore();
        now.close();
        return;
      }
      returnTo.current = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null;
      document.documentElement.dataset.input = "keyboard";
      show();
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

  // A click anywhere else closes it.
  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (inside(e.target)) return;
      returnTo.current = null;
      close();
    };
    document.addEventListener("pointerdown", onDown);
    return () => document.removeEventListener("pointerdown", onDown);
  }, [open]);

  const run = (item: Action) => {
    restore();
    close();
    void item.run();
  };
  const openSub = (el: HTMLElement) => setSub({ label: el.dataset.sub as Sub["label"], top: el.offsetTop });

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    // Keys pressed here are the menu's: the editor doesn't act on them behind it.
    e.stopPropagation();
    const at = document.activeElement as HTMLElement | null;
    const inMain = !!mainRef.current?.contains(at);
    if (sub && (e.key === "ArrowLeft" || e.key === "Escape")) {
      e.preventDefault();
      mainRef.current?.querySelector<HTMLElement>(`[data-sub="${sub.label}"]`)?.focus();
      setSub(null);
    } else if (inMain && e.key === "ArrowRight" && at?.dataset.sub) {
      e.preventDefault();
      // Pointed at, it is open already.
      if (sub) subRef.current?.querySelector<HTMLElement>(ITEM)?.focus();
      else openSub(at);
    } else if (e.key === "Escape") {
      e.preventDefault();
      if (open && !returnTo.current) trigger.current?.focus();
      else restore();
      close();
    } else if (e.key === "Tab" && open) {
      // On to the next control, as from the name itself; nothing is given back.
      trigger.current?.focus();
      returnTo.current = null;
      close();
    } else if (at === trigger.current && ["ArrowDown", "ArrowUp", "Enter", " "].includes(e.key)) {
      e.preventDefault();
      show(e.key === "ArrowUp");
    }
  };

  const list = (of: Item[]) =>
    of.map((item, i) =>
      item === "separator" ? (
        <MenuSeparator key={i} />
      ) : "heading" in item ? (
        <MenuHeading key={i}>{item.heading}</MenuHeading>
      ) : "items" in item ? (
        <MenuItem key={item.label} data-sub={item.label} aria-haspopup="menu" aria-expanded={sub?.label === item.label} detail={<ChevronRight size={14} aria-hidden className={styles.more} />} onClick={(e) => openSub(e.currentTarget)}>
          {item.label}
        </MenuItem>
      ) : (
        <Fragment key={item.label}>
          <MenuItem keys={item.keys} checked={item.checked} radio={!!item.radio} danger={!!item.danger} disabled={item.disabled} onClick={() => run(item)}>
            {item.label}
          </MenuItem>
        </Fragment>
      ),
    );

  return (
    <>
      <div
        ref={rootRef}
        className={styles.root}
        onKeyDown={onKeyDown}
        onBlur={(e) => {
          if (!e.relatedTarget || inside(e.relatedTarget)) return;
          close();
          returnTo.current = null;
        }}
      >
        <h1 className={styles.title}>
          <span role="menubar" aria-label="Editor" className={styles.bar}>
            <button ref={trigger} type="button" role="menuitem" aria-haspopup="menu" aria-expanded={open} title={path} className={styles.trigger} onClick={() => (open ? close() : show())}>
              <span className={styles.name}>{name}</span>
              <ChevronDown size={14} aria-hidden className={styles.chevron} />
            </button>
          </span>
        </h1>
        {open && (
          <div
            ref={mainRef}
            className={`${menuSurface} ${styles.menu}`}
            onPointerOver={(e: ReactPointerEvent) => {
              const el = (e.target as Element).closest<HTMLElement>('[role^="menuitem"]');
              if (el?.dataset.sub) sub?.label !== el.dataset.sub && openSub(el);
              else if (el && sub) {
                // What closes can hold the focus: it goes to what is pointed at, and stays in the menu.
                const from = mainRef.current!.querySelector<HTMLElement>(`[data-sub="${sub.label}"]`);
                (el.matches(ITEM) ? el : from)?.focus();
                setSub(null);
              }
            }}
          >
            <Menu label="Project">{list(items)}</Menu>
          </div>
        )}
        {open && beside && (
          <div key={beside.label} data-of={beside.label} ref={subRef} className={`${menuSurface} ${styles.sub}`} style={{ top: `calc(100% + ${sub!.top - 14}px)` }}>
            <Menu label={beside.label}>{list(beside.items)}</Menu>
          </div>
        )}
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
