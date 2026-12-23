/**
 * The timeline's edit commands, for the menu bar: the same functions its keys run (Timeline sets them while
 * mounted), so Edit → Split at playhead and Ctrl+K can't drift apart.
 */
export type TimelineCommand = "split" | "splitAll" | "trimStart" | "trimEnd" | "rippleDelete" | "delete" | "pair" | "group" | "ungroup";
export const timelineCommands: Partial<Record<TimelineCommand, () => unknown>> = {};
