import { useHelp } from "../features/help/HelpMenu";
import { Fragment, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { pairPlan } from "../domain/pairs";
import { ChevronDown, ChevronRight } from "lucide-react";
import { Menu, MenuItem, MenuSeparator, menuSurface } from "../components/Menu";
import { devApp } from "../devApp";
import { ProjectSettingsDialog } from "../features/home/ProjectSettingsDialog";
import { draftOf, newSettings } from "../features/home/projectSettings";
import { timelineCommands, type TimelineCommand } from "../features/timeline/commands";
import { HISTORY_KEYS, isMac } from "../platform";
import { useEditor, useEditorApi, type Theme } from "../state/store";
import { toggleHistory } from "./layout/commands";
import { isVisible } from "./layout/model";
import { useLayout } from "./layout/store";
import type { PanelId } from "./layout/types";
import { isEditable } from "./spaceKey";
import { useSwitchTheme } from "./themeTransition";
import styles from "./ProjectMenu.module.css";

type Action = { label: string; keys?: string; checked?: boolean; radio?: boolean; danger?: boolean; disabled?: boolean; run: () => unknown };
/** One that opens a menu beside it. `detail` is what is chosen in there. */
type More = { label: string; detail?: string | undefined; items: Item[] };
type Item = Action | "separator" | More;
/** An open menu beside the one before it, and how far under the project's name it begins. */
type Sub = { label: string; top: number };

const PANELS: [PanelId, string][] = [
  ["media", "Media"],
  ["agent", "Chat"],
  ["properties", "Properties"],
  ["history", "History"],
];
const THEMES: [Theme, string][] = [
  ["light", "Light"],
  ["dark", "Dark"],
  ["system", "Follow system"],
];
const ITEM = '[role^="menuitem"]:not(:disabled)';

/**
 * The project's name, and under it the one menu of the editor: Home, projects, Export, Edit and View (each opening
 * beside it, and Theme beside View), shortcuts and Settings. Alt on its own opens it, and closes it again; arrows move through it, right opens
 * a menu beside it and left closes that, Enter or Space runs an item, Escape closes one level, and focus goes back to where
 * it was. Alt with another key or a click (nudges, Alt+drag) is left alone. Items run the same code as their keys.
 */
export function ProjectMenu() {
  const api = useEditorApi();
  // Only what the menu shows: the whole store changes every frame while playing.
  const name = useEditor((st) => st.project?.name ?? "");
  const file = useEditor((st) => st.project?.path);
  const canUndo = useEditor((st) => st.canUndo);
  const canRedo = useEditor((st) => st.canRedo);
  const railTool = useEditor((st) => st.railTool);
  const theme = useEditor((st) => st.theme);
  const switchTheme = useSwitchTheme();
  const s = api.getState();
  const layout = useLayout((l) => l.layout);
  const exportBlocked = useEditor((st) => st.unsupported("export"));
  const [open, setOpen] = useState(false);
  /** What is open beside the menu: Edit, or View, or View and then Theme. */
  const [path, setPath] = useState<Sub[]>([]);
  const [newProject, setNewProject] = useState(false);
  const dialogReturn = useRef<Element | null>(null);
  const askNewProject = () => {
    dialogReturn.current = document.activeElement;
    setNewProject(true);
  };
  const closeDialog = () => {
    setNewProject(false);
    if (dialogReturn.current instanceof HTMLElement && dialogReturn.current.isConnected) dialogReturn.current.focus();
  };
  const rootRef = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  /** The open menus, the project's own first. */
  const levels = useRef<(HTMLDivElement | null)[]>([]);
  const fromEnd = useRef(false);
  const onEdit = useRef(false);
  /** Where focus was before Alt opened the menu; it goes back there on Escape, Alt, or once an item runs. Only Alt sets it. */
  const returnTo = useRef<HTMLElement | null>(null);

  const shown = (p: PanelId) => isVisible(layout, p) && (p !== "media" || railTool === "media");
  const pairing = s.project && !s.unsupported("link") ? pairPlan(s.project.sequence, s.selectedClipIds) : null;
  const timeline = (c: TimelineCommand) => ({ disabled: !timelineCommands[c], run: () => timelineCommands[c]?.() });
  const help = useHelp();
  const items: Item[] = [
    { label: "Back to Home", run: () => s.goHome() },
    "separator",
    { label: "New project", keys: "Ctrl+N", run: askNewProject },
    { label: "Open project", keys: "Ctrl+O", run: () => void s.chooseProject() },
    { label: "Project settings", run: () => s.openSettings("project") },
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
        { label: pairing && pairing.linked ? "Link picture and sound" : "Separate picture and sound", keys: "Ctrl+L", ...timeline("pair"), ...(pairing ? {} : { disabled: true }) },
        ...(s.unsupported("group")
          ? []
          : [
              { label: "Group", keys: "Ctrl+G", ...timeline("group"), ...(s.selectedClipIds.length > 1 ? {} : { disabled: true }) },
              { label: "Ungroup", keys: "Ctrl+Shift+G", ...timeline("ungroup"), ...((s.selectedPart ?? s.openedPart) ? {} : { disabled: true }) },
            ]),
        "separator",
        { label: "Delete, close the gap", keys: "Shift+Del", ...timeline("rippleDelete") },
        { label: "Delete", keys: "Del", danger: true, ...timeline("delete") },
      ],
    },
    {
      label: "View",
      items: [
        ...PANELS.filter(([id]) => id !== "history" || s.client.historyPage).map(([id, label]): Item => ({
          label,
          checked: shown(id),
          ...(id === "history" ? { keys: HISTORY_KEYS } : {}),
          run: () => {
            if (id === "history") return toggleHistory();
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
        { label: "Theme", detail: THEMES.find(([id]) => id === theme)?.[1], items: THEMES.map(([id, label]) => ({ label, radio: true, checked: theme === id, run: () => switchTheme(id) })) },
        { label: "Reset layout", run: () => useLayout.getState().reset() },
      ],
    },
    "separator",
    {
      label: "Help",
      items: [
        ...(help.sample ? [{ label: "Sample film", run: help.sample }] : []),
        { label: "Set up the chat", run: help.chat },
        "separator",
        { label: "Keyboard shortcuts", keys: "?", run: help.shortcuts },
        { label: "Report a problem", run: help.report },
      ],
    },
    { label: "Settings", keys: "Ctrl+,", run: () => s.openSettings() },
    ...(devApp ? (["separator", { label: `Engine ${devApp.engine}`, disabled: true, run: () => {} }] satisfies Item[]) : []),
  ];
  const beside: More[] = [];
  for (const { label } of path) {
    const next = (beside.at(-1)?.items ?? items).find((i): i is More => typeof i === "object" && "items" in i && i.label === label);
    if (next) beside.push(next);
  }

  const inside = (el: EventTarget | null) => el instanceof Node && !!rootRef.current?.contains(el);
  const restore = () => {
    const to = returnTo.current;
    returnTo.current = null;
    if (to?.isConnected && !inside(to)) to.focus();
    else (document.activeElement as HTMLElement | null)?.blur();
  };
  const close = () => {
    setOpen(false);
    setPath([]);
  };
  const show = (last = false, byAlt = false) => {
    fromEnd.current = last;
    onEdit.current = byAlt;
    setOpen(true);
  };
  // Menu puts the focus on its first item by itself. Opened by Alt it is on Edit: Enter then opens that, and doesn't
  // leave the project.
  useLayoutEffect(() => {
    if (open && onEdit.current) levels.current[0]!.querySelector<HTMLElement>('[aria-haspopup="menu"]')?.focus();
    else if (open && fromEnd.current) [...levels.current[0]!.querySelectorAll<HTMLElement>(ITEM)].at(-1)?.focus();
  }, [open]);

  const latest = useRef({ open, close, restore });
  latest.current = { open, close, restore };
  // Alt pressed and let go on its own opens the menu, or closes it.
  useEffect(() => {
    // On a Mac Option is no menu key.
    if (isMac) return;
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
      show(false, true);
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
  /** Opens what stands beside `el`, a line of the menu at `level`, its first line a little above that one. */
  const openSub = (level: number, el: HTMLElement) => setPath([...path.slice(0, level), { label: el.dataset.sub!, top: (path[level - 1]?.top ?? 2) + el.offsetTop - 13 }]);
  const lineOf = (level: number) => levels.current[level]?.querySelector<HTMLElement>(`[data-sub="${path[level]?.label}"]`);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    // Keys pressed here are the menu's: the editor doesn't act on them behind it.
    e.stopPropagation();
    const at = document.activeElement as HTMLElement | null;
    const level = levels.current.findIndex((l) => l?.contains(at));
    if (path.length && (e.key === "ArrowLeft" || e.key === "Escape")) {
      e.preventDefault();
      lineOf(path.length - 1)?.focus();
      setPath(path.slice(0, -1));
    } else if (level >= 0 && e.key === "ArrowRight" && at?.dataset.sub) {
      e.preventDefault();
      // Pointed at, it is open already.
      if (path[level]?.label === at.dataset.sub) levels.current[level + 1]?.querySelector<HTMLElement>(ITEM)?.focus();
      else openSub(level, at);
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

  const list = (of: Item[], level: number) => {
    // Where some have a check, the others keep its place.
    const checks = of.some((i) => i !== "separator" && "run" in i && i.checked !== undefined);
    return of.map((item, i) =>
      item === "separator" ? (
        <MenuSeparator key={i} />
      ) : "items" in item ? (
        <MenuItem key={item.label} data-sub={item.label} aria-haspopup="menu" aria-expanded={path[level]?.label === item.label} icon={checks ? <></> : undefined} detail={<span className={styles.more}>{item.detail}<ChevronRight size={14} aria-hidden /></span>} onClick={(e) => openSub(level, e.currentTarget)}>
          {item.label}
        </MenuItem>
      ) : (
        <Fragment key={item.label}>
          <MenuItem icon={checks && item.checked === undefined ? <></> : undefined} keys={item.keys} checked={item.checked} radio={!!item.radio} danger={!!item.danger} disabled={item.disabled} onClick={() => run(item)}>
            {item.label}
          </MenuItem>
        </Fragment>
      ),
    );
  };
  /** Pointing at a line opens what stands beside it, and closes what stood beside another. */
  const onPointerOver = (level: number) => (e: ReactPointerEvent) => {
    const el = (e.target as Element).closest<HTMLElement>('[role^="menuitem"]');
    if (!el) return;
    if (el.dataset.sub) {
      if (path[level]?.label !== el.dataset.sub) openSub(level, el);
    } else if (path[level]) {
      // What closes can hold the focus: it goes to what is pointed at, and stays in the menu.
      (el.matches(ITEM) ? el : lineOf(level))?.focus();
      setPath(path.slice(0, level));
    }
  };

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
            <button ref={trigger} type="button" role="menuitem" aria-haspopup="menu" aria-expanded={open} title={file} className={styles.trigger} onClick={() => (open ? close() : show())}>
              <span className={styles.name}>{name}</span>
              <ChevronDown size={14} aria-hidden className={styles.chevron} />
            </button>
          </span>
        </h1>
        {open && (
          <div ref={(el) => void (levels.current[0] = el)} className={`${menuSurface} ${styles.menu}`} onPointerOver={onPointerOver(0)}>
            <Menu label="Project">{list(items, 0)}</Menu>
          </div>
        )}
        {open &&
          beside.map((menu, i) => (
            <div
              key={menu.label}
              ref={(el) => void (levels.current[i + 1] = el)}
              data-of={menu.label}
              className={`${menuSurface} ${styles.sub}`}
              style={{ top: `calc(100% + ${path[i]!.top}px)` }}
              onPointerOver={onPointerOver(i + 1)}
            >
              <Menu label={menu.label}>{list(menu.items, i + 1)}</Menu>
            </div>
          ))}
      </div>
      {newProject && (
        <ProjectSettingsDialog
          initial={draftOf("Untitled project")}
          onSubmit={async (d, folder) => {
            await api.getState().createProject(d.name, folder, newSettings(d));
            // The new project is open in this same editor, so nothing unmounts the dialog: close it here, and give
            // no focus back to a control of the project that was shown before.
            dialogReturn.current = null;
            setNewProject(false);
          }}
          onClose={closeDialog}
        />
      )}
    </>
  );
}
