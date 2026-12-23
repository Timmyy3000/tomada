import { expect, it } from "vitest";
import { SHORTCUT_GROUPS } from "../features/shortcuts/shortcuts";
import { ariaKeys, isHistoryModifier, keyLabel } from "../platform";

it("writes keys as a Mac does, and leaves them alone elsewhere", () => {
  const mac = (k: string) => keyLabel(k, true);
  expect(["Ctrl+Z", "Ctrl+Shift+Z", "Ctrl+,", "Ctrl+=", "Alt+Shift+← / →", "Ctrl+click", "Shift+drag the ruler", "Alt+Backspace", "Shift+Delete", "Control+H", "V", "\\"].map(mac)).toEqual([
    "⌘Z", "⇧⌘Z", "⌘,", "⌘=", "⌥⇧← / →", "⌘ click", "⇧ drag the ruler", "⌥⌫", "⇧⌦", "⌃H", "V", "\\",
  ]);
  for (const k of SHORTCUT_GROUPS.flatMap((g) => g.items).flatMap((s) => s.keys)) {
    expect(keyLabel(k, false)).toBe(k);
    expect(mac(k)).not.toMatch(/Ctrl|Alt|Shift/);
  }
  expect(ariaKeys("Ctrl+Shift+Z Ctrl+Y", true)).toBe("Meta+Shift+Z Meta+Y");
  expect(ariaKeys("Ctrl+Z", false)).toBe("Control+Z");
});

it("leaves Cmd+H to the Mac, which hides the app with it", () => {
  const cmd = { ctrlKey: false, metaKey: true };
  expect(isHistoryModifier(cmd, true)).toBe(false);
  expect(isHistoryModifier(cmd, false)).toBe(true);
  expect(isHistoryModifier({ ctrlKey: true, metaKey: false }, true)).toBe(true);
});
