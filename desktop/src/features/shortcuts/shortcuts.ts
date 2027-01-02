/**
 * Every keyboard shortcut and pointer gesture the app implements: the one registry behind the `?` sheet and
 * Settings → Keyboard shortcuts. Each entry is backed by a handler; when a handler changes, change its entry here.
 * Keys are alternatives, primary first: ["Ctrl+Shift+Z", "Ctrl+Y"]. `tab` puts an entry in the Settings reference
 * (24D–G), which shows the primary and one alternate.
 */
import { HISTORY_KEYS, isMac, keyLabel } from "../../platform";

export type ReferenceTab = "Editing" | "Timeline" | "Playback" | "Tools";
export type Shortcut = { action: string; keys: string[]; tab?: ReferenceTab };
export type ShortcutGroup = { title: string; items: Shortcut[] };

export const SHORTCUT_GROUPS: ShortcutGroup[] = [
  {
    title: "Playback",
    items: [
      { action: "Play or pause", keys: ["Space"], tab: "Playback" }, // EditorShell, spaceKey.ts
      { action: "Play backward", keys: ["J"], tab: "Playback" }, // Viewer
      { action: "Stop", keys: ["K"], tab: "Playback" },
      { action: "Play forward", keys: ["L"], tab: "Playback" },
      { action: "Previous or next frame", keys: ["← / →"], tab: "Playback" }, // Viewer onRootKey, Timeline
      { action: "Mark in", keys: ["I"], tab: "Playback" }, // Viewer on Source, Timeline range on the timeline
      { action: "Mark out", keys: ["O"], tab: "Playback" },
      { action: "Expand the viewer", keys: ["F"] },
      { action: "Leave the expanded viewer", keys: ["Esc"] }, // EditorShell
      { action: "Review the film", keys: ["R"], tab: "Playback" }, // ReviewKeys
    ],
  },
  {
    title: "Editing",
    items: [
      { action: "Undo", keys: ["Ctrl+Z"], tab: "Editing" }, // EditorShell
      { action: "Redo", keys: ["Ctrl+Shift+Z", "Ctrl+Y"], tab: "Editing" },
      { action: "History", keys: [HISTORY_KEYS], tab: "Editing" },
      { action: "Split at playhead", keys: ["Ctrl+K", "Ctrl+B"], tab: "Editing" },
      { action: "Split every track", keys: ["Ctrl+Shift+K", "Ctrl+Shift+B"], tab: "Editing" },
      { action: "Separate or link picture and sound", keys: ["Ctrl+L"], tab: "Editing" },
      { action: "Group clips", keys: ["Ctrl+G"], tab: "Editing" },
      { action: "Take a group apart", keys: ["Ctrl+Shift+G"], tab: "Editing" },
      { action: "Make a scene", keys: ["Ctrl+Alt+G"], tab: "Editing" },
      { action: "Delete, close the gap", keys: ["Shift+Delete", "Alt+Backspace"], tab: "Editing" },
      { action: "Trim start to playhead", keys: ["Q"], tab: "Editing" }, // Timeline ripple (13E)
      { action: "Trim end to playhead", keys: ["W"], tab: "Editing" },
      { action: "Delete selection", keys: ["Delete", "Backspace"], tab: "Editing" }, // leaves a gap
      { action: "Select all", keys: ["Ctrl+A"], tab: "Editing" }, // Timeline
      { action: "Insert selected media at playhead", keys: [","], tab: "Tools" }, // Viewer
    ],
  },
  {
    title: "Timeline",
    items: [
      { action: "Selection tool", keys: ["V"], tab: "Tools" }, // Timeline
      { action: "Razor tool", keys: ["C"], tab: "Tools" },
      { action: "Toggle snapping", keys: ["S"], tab: "Timeline" },
      { action: "Zoom in", keys: ["=", "Ctrl+="], tab: "Timeline" },
      { action: "Zoom out", keys: ["-", "Ctrl+-"], tab: "Timeline" },
      { action: "Fit timeline", keys: ["\\", "Shift+Z"], tab: "Timeline" },
      { action: "Nudge one frame", keys: ["Alt+← / →"], tab: "Timeline" },
      { action: "Nudge five frames", keys: ["Alt+Shift+← / →"], tab: "Timeline" },
      { action: "Zoom around pointer", keys: ["Ctrl+wheel"], tab: "Timeline" },
      { action: "Move the playhead", keys: ["Click the ruler"] },
      { action: "Add to the selection", keys: ["Shift+click", "Ctrl+click"] },
      { action: "Select one clip of a linked pair", keys: ["Alt+click"] },
      { action: "Go inside a group", keys: ["Double-click it"] },
      { action: "Open a scene", keys: ["Double-click it", "Enter"] },
      { action: "Back to the film", keys: ["Alt+↑"], tab: "Timeline" },
      { action: "Trim one clip of a linked pair", keys: ["Alt+drag an edge"] },
      { action: "Mark a range", keys: ["Shift+drag the ruler"] },
      { action: "Clear the range", keys: ["Esc"] },
    ],
  },
  {
    title: "Chat",
    items: [
      { action: "Mention a clip, track or range", keys: ["@"] }, // Composer
      { action: "Reference a clip", keys: ["Alt+drag it to the chat"] }, // Timeline clip draggable when Alt is held
      { action: "Reference a track", keys: ["Drag its icon to the chat"] },
      { action: "Reference a range", keys: ["Drag a marked range to the chat"] },
      { action: "Send", keys: ["Enter"] },
      { action: "New line", keys: ["Shift+Enter"] },
      { action: "Stop picking on the timeline", keys: ["Esc"] },
    ],
  },
  {
    title: "Panels, lists and menus",
    items: [
      { action: "Move between controls", keys: ["Tab", "Shift+Tab"] },
      { action: "Move in a list or menu", keys: ["↑", "↓", "Home", "End"] }, // MediaPanel, menus
      { action: "Switch panel tabs", keys: ["←", "→", "Home", "End"] }, // StackView onTabKey
      { action: "Move a panel", keys: ["Drag its tab"] }, // layout/drag.ts
      { action: "Cancel moving a panel", keys: ["Esc"] },
      { action: "Resize a panel from its divider", keys: ["Arrow keys", "Shift+arrow keys"] }, // Splitter
      { action: "Collapse or reset a panel from its divider", keys: ["Enter"] },
    ],
  },
  {
    title: "App",
    items: [
      { action: "New project", keys: ["Ctrl+N"], tab: "Tools" }, // Home
      { action: "Open project", keys: ["Ctrl+O"], tab: "Tools" },
      { action: "Open settings", keys: ["Ctrl+,"], tab: "Tools" }, // SettingsDialog
      { action: "Keyboard shortcuts", keys: ["?"], tab: "Tools" }, // ShortcutsSheet
    ],
  },
];

export const REFERENCE_TABS: ReferenceTab[] = ["Editing", "Timeline", "Playback", "Tools"];

/** Settings' reference rows for a tab, in the order 24D–G show them. */
export function referenceRows(tab: ReferenceTab): Shortcut[] {
  const rows = SHORTCUT_GROUPS.flatMap((g) => g.items).filter((s) => s.tab === tab);
  // Tools reads tools first, then insert, then the app's own keys (24G).
  return tab === "Tools" ? [...rows.filter((s) => s.keys[0] === "V" || s.keys[0] === "C"), ...rows.filter((s) => s.keys[0] !== "V" && s.keys[0] !== "C")] : rows;
}

/** A key as the reference writes it: "Ctrl+Shift+Z" → "Ctrl + Shift + Z" (a "+" key itself stays), on a Mac "⇧⌘Z". */
export const spacedKey = (key: string, mac = isMac) => (mac ? keyLabel(key, mac) : key.replace(/(?<=\S)\+(?=\S)/g, " + "));
