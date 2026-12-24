import type { ComponentProps } from "react";
import { flushSync } from "react-dom";
import { ArrowLeftToLine, ArrowRightToLine, Blend, Captions, Film, Magnet, MousePointer2, Move3d, Scissors, Settings, SlidersVertical, WandSparkles, type LucideIcon } from "lucide-react";
import { IconButton } from "../../components/Button";
import { ariaKeys, keyLabel } from "../../platform";
import { useEditor, useEditorApi, type RailTool } from "../../state/store";
import { Gear, useGearLabel } from "../settings/Gear";
import { timelineCommands } from "../timeline/commands";
import { useLayout } from "../../app/layout/store";
import { isVisible, locate, shownStacks } from "../../app/layout/model";
import { COLUMN_ID, stackId } from "../../app/layout/ids";
import styles from "./ToolRail.module.css";

/** Ids for the rail's Media button and Media's own collapse button, for focus return. */
export const RAIL_MEDIA_ID = "rail-media";
export const MEDIA_COLLAPSE_ID = "media-collapse";

/** The Media panel is on screen when Media is the rail tool and its tab is visible (layout store). */
export function useMediaOpen() {
  const media = useEditor((s) => s.railTool === "media");
  const visible = useLayout((s) => isVisible(s.layout, "media"));
  return media && visible;
}
/**
 * What the rail's Media button controls: the stack holding Media when it is on screen, otherwise
 * the column Media is docked in.
 */
function useMediaControls() {
  return useLayout(({ layout }) => {
    const at = locate(layout, "media");
    if (!at) return COLUMN_ID.left;
    return shownStacks(layout[at.side]).includes(at.stackIndex) ? stackId(at.side, at.stackIndex) : COLUMN_ID[at.side];
  });
}

/** The column Media is docked in; the left one by default. */
export const mediaSide = () => locate(useLayout.getState().layout, "media")?.side ?? "left";
/** Collapse Media's column, or bring Media back (its tab and its column). */
export const setMediaCollapsed = (collapsed: boolean) =>
  collapsed ? useLayout.getState().setCollapsed(mediaSide(), true) : useLayout.getState().focusPanel("media");

export const TOOLS: { id: RailTool; label: string; Icon: LucideIcon }[] = [
  { id: "media", label: "Media", Icon: Film },
  { id: "captions", label: "Captions", Icon: Captions },
  { id: "effects", label: "Effects", Icon: WandSparkles },
  { id: "transitions", label: "Transitions", Icon: Blend },
  { id: "motion", label: "Motion", Icon: Move3d },
];

/**
 * The tool rail: what the left panels show, the timeline's tools, and at its foot the mixer and Settings.
 * A library tool opens its panel, or closes it when it is the one showing; Media also takes the focus into it.
 */
export function ToolRail() {
  const api = useEditorApi();
  const railTool = useEditor((s) => s.railTool);
  const gear = useGearLabel();
  const tool = useEditor((s) => s.tool);
  const snapping = useEditor((s) => s.snapping);
  const mixerOpen = useEditor((s) => s.mixerOpen);
  const noSplit = useEditor((s) => s.unsupported("split"));
  const visible = useLayout((s) => isVisible(s.layout, "media"));
  const mediaControls = useMediaControls();
  const press = (id: RailTool, byKeyboard: boolean) => {
    const s = api.getState();
    if (s.railTool === id && isVisible(useLayout.getState().layout, "media")) {
      setMediaCollapsed(true);
      return;
    }
    // Commit first so the panel is visible before focus moves into it.
    flushSync(() => {
      s.setRailTool(id);
      setMediaCollapsed(false);
    });
    if (id === "media" && byKeyboard) (document.getElementById("tab-media") ?? document.getElementById(MEDIA_COLLAPSE_ID))?.focus();
  };
  const button = (label: string, Icon: LucideIcon, title: string, props: Partial<ComponentProps<typeof IconButton>>) => (
    <IconButton label={label} title={title} className={styles.tool} {...props}>
      <Icon size={18} strokeWidth={1.7} aria-hidden />
    </IconButton>
  );
  return (
    <div
      className={styles.rail}
      onClick={(e) => {
        // The timeline's keys (V, S, Q …) work while nothing in particular has the focus: a click leaves none behind.
        // Reached by keyboard it stays, or goes into Media with the panel it opens.
        const at = document.activeElement as HTMLElement | null;
        if (e.detail > 0 && e.currentTarget.contains(at)) at!.blur();
      }}
    >
      {TOOLS.map(({ id, label, Icon }) => (
        <IconButton key={id} {...(id === "media" ? { id: RAIL_MEDIA_ID } : {})} label={label} aria-expanded={railTool === id && visible} aria-controls={mediaControls} className={styles.tool} onClick={(e) => press(id, e.detail === 0)}>
          <Icon size={19} strokeWidth={1.7} aria-hidden />
        </IconButton>
      ))}
      <span className={styles.gap} />
      {button("Selection tool", MousePointer2, "Selection tool  V", { "aria-keyshortcuts": "V", "aria-pressed": tool === "select", onClick: () => api.getState().setTool("select") })}
      {button("Razor tool", Scissors, noSplit ?? "Razor tool: click a clip to split it  C", { "aria-keyshortcuts": "C", "aria-pressed": tool === "razor", disabled: noSplit !== null, onClick: () => api.getState().setTool("razor") })}
      {button("Snapping", Magnet, "Snap to edges and playhead  S", { "aria-keyshortcuts": "S", "aria-pressed": snapping, className: `${styles.tool} ${styles.snap}`, onClick: () => api.getState().toggleSnapping() })}
      {/* Where there is nothing to trim they say why, as Q and W do. */}
      {button("Trim start to playhead", ArrowLeftToLine, "Trim start to playhead  Q", { "aria-keyshortcuts": "Q", onClick: () => void timelineCommands.trimStart?.() })}
      {button("Trim end to playhead", ArrowRightToLine, "Trim end to playhead  W", { "aria-keyshortcuts": "W", onClick: () => void timelineCommands.trimEnd?.() })}
      <span className={styles.space} />
      {button("Audio mixer", SlidersVertical, mixerOpen ? "Close the Audio mixer" : "Open the Audio mixer", { "aria-pressed": mixerOpen, onClick: () => api.getState().setMixerOpen(!mixerOpen) })}
      <IconButton label={gear} title={`${gear}  ${keyLabel("Ctrl+,")}`} className={styles.tool} aria-keyshortcuts={ariaKeys("Ctrl+,")} onClick={() => api.getState().openSettings()}>
        <Gear>
          <Settings size={18} strokeWidth={1.7} aria-hidden />
        </Gear>
      </IconButton>
    </div>
  );
}
