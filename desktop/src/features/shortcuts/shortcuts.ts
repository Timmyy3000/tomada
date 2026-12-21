/**
 * Every keyboard shortcut and pointer gesture the app implements, for the Keyboard
 * Shortcuts sheet. Each entry is backed by a handler; when a handler changes, change
 * its entry here. Keys are listed as alternatives: ["Ctrl+Shift+Z", "Ctrl+Y"].
 */
export type Shortcut = { action: string; keys: string[] };
export type ShortcutGroup = { title: string; items: Shortcut[] };

export const SHORTCUT_GROUPS: ShortcutGroup[] = [
  {
    title: "Playback",
    items: [
      { action: "Play or pause", keys: ["Space"] }, // EditorShell, spaceKey.ts
      { action: "Play backward", keys: ["J"] }, // Viewer
      { action: "Pause", keys: ["K"] },
      { action: "Play forward", keys: ["L"] },
      { action: "Previous or next frame", keys: ["←", "→"] }, // Viewer onRootKey, Timeline
      { action: "Expand the viewer", keys: ["F"] },
      { action: "Leave the expanded viewer", keys: ["Esc"] }, // EditorShell
      { action: "Mark in or out", keys: ["I", "O"] }, // Viewer on Source, Timeline range on the timeline
    ],
  },
  {
    title: "Editing",
    items: [
      { action: "Undo", keys: ["Ctrl+Z"] }, // EditorShell
      { action: "Redo", keys: ["Ctrl+Shift+Z", "Ctrl+Y"] },
      { action: "Select all", keys: ["Ctrl+A"] }, // Timeline
      { action: "Split at the playhead", keys: ["Ctrl+K", "Ctrl+B"] },
      { action: "Split every track at the playhead", keys: ["Ctrl+Shift+K", "Ctrl+Shift+B"] },
      { action: "Trim start to playhead", keys: ["Q"] }, // Timeline ripple (13E)
      { action: "Trim end to playhead", keys: ["W"] },
      { action: "Delete selection, leaving a gap", keys: ["Delete", "Backspace"] },
      { action: "Ripple delete", keys: ["Shift+Delete", "Alt+Backspace"] },
      { action: "Nudge selected clips by a frame", keys: ["Alt+←", "Alt+→"] },
      { action: "Nudge selected clips by 5 frames", keys: ["Alt+Shift+←", "Alt+Shift+→"] },
      { action: "Insert from the Source at the playhead", keys: [","] }, // Viewer
    ],
  },
  {
    title: "Timeline",
    items: [
      { action: "Selection tool", keys: ["V"] }, // Timeline
      { action: "Razor tool", keys: ["C"] },
      { action: "Snapping", keys: ["S"] },
      { action: "Zoom in or out", keys: ["=", "-", "Ctrl+=", "Ctrl+-"] },
      { action: "Zoom", keys: ["Ctrl+scroll"] },
      { action: "Fit the whole cut", keys: ["\\", "Shift+Z"] },
      { action: "Move the playhead", keys: ["Click the ruler"] },
      { action: "Add to the selection", keys: ["Shift+click", "Ctrl+click"] },
      { action: "Select one clip of a linked pair", keys: ["Alt+click"] },
      { action: "Trim one clip of a linked pair", keys: ["Alt+drag an edge"] },
      { action: "Mark a range", keys: ["Shift+drag the ruler"] },
      { action: "Clear the range", keys: ["Esc"] },
    ],
  },
  {
    title: "Agent",
    items: [
      { action: "Mention a clip, track or range", keys: ["@"] }, // Composer
      { action: "Reference a clip", keys: ["Alt+drag it to the Agent"] }, // Timeline clip draggable when Alt is held
      { action: "Reference a track", keys: ["Drag its icon to the Agent"] },
      { action: "Reference a range", keys: ["Drag a marked range to the Agent"] },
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
      { action: "Keyboard shortcuts", keys: ["?"] },
    ],
  },
  {
    title: "Projects",
    items: [
      { action: "New project", keys: ["Ctrl+N"] }, // Home
      { action: "Open project", keys: ["Ctrl+O"] },
    ],
  },
];
