/**
 * What differs on a Mac for the person at the keyboard. By the user agent, as in WindowControls: a Mac's webview always
 * reports "Macintosh".
 */
export const isMac = typeof navigator !== "undefined" && /\bMacintosh\b/.test(navigator.userAgent);

/** History's key. Cmd+H hides an app on a Mac, so there it is the Control key itself, which "Ctrl" doesn't mean on one. */
export const HISTORY_KEYS = isMac ? "Control+H" : "Ctrl+H";

/** Whether a pressed H with Ctrl or Cmd is History's. */
export const isHistoryModifier = (e: Pick<KeyboardEvent, "ctrlKey" | "metaKey">, mac = isMac) => e.ctrlKey || (e.metaKey && !mac);

/** Who couldn't open a file or show it. */
export const SYSTEM = isMac ? "Your Mac" : "Windows";

/** The computer Tomada runs on. */
export const COMPUTER = isMac ? "Mac" : "PC";

const SIGNS: Record<string, string> = { Control: "⌃", Alt: "⌥", Shift: "⇧", Ctrl: "⌘" };
const NAMES: Record<string, string> = { Delete: "⌦", Del: "⌦", Backspace: "⌫" };

/** Keys as they are written here ("Ctrl+Shift+Z"), for people: as they are, and on a Mac with its signs (⇧⌘Z). */
export function keyLabel(keys: string, mac = isMac): string {
  if (!mac) return keys;
  const parts = keys.split(/\+(?=.)/);
  const last = parts.pop()!;
  const signs = Object.keys(SIGNS).filter((k) => parts.includes(k)).map((k) => SIGNS[k]);
  // "⌘ click", but "⌘K".
  return signs.join("") + (signs.length && /^[a-z]/.test(last) ? " " : "") + (NAMES[last] ?? last);
}

/** The same for aria-keyshortcuts: "Control+Shift+Z", on a Mac "Meta+Shift+Z". */
export const ariaKeys = (keys: string, mac = isMac) => keys.replace(/\bCtrl\b/g, mac ? "Meta" : "Control");
