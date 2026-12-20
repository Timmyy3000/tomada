import { flushSync } from "react-dom";
import { Ellipsis, Film, Music, Type, WandSparkles, type LucideIcon } from "lucide-react";
import { IconButton } from "../../components/Button";
import { useEditor, useEditorApi, type RailTool } from "../../state/store";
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
  const railTool = useEditor((s) => s.railTool);
  return useLayout(({ layout }) => {
    const at = locate(layout, "media");
    if (!at) return COLUMN_ID.left;
    return shownStacks(layout[at.side], railTool).includes(at.stackIndex) ? stackId(at.side, at.stackIndex) : COLUMN_ID[at.side];
  });
}

/** The column Media is docked in; the left one by default. */
export const mediaSide = () => locate(useLayout.getState().layout, "media")?.side ?? "left";
/** Collapse Media's column, or bring Media back (its tab and its column). */
export const setMediaCollapsed = (collapsed: boolean) =>
  collapsed ? useLayout.getState().setCollapsed(mediaSide(), true) : useLayout.getState().focusPanel("media");

const TOOLS: { id: RailTool; label: string; Icon: LucideIcon }[] = [
  { id: "media", label: "Media", Icon: Film },
  { id: "audio", label: "Audio", Icon: Music },
  { id: "text", label: "Text", Icon: Type },
  { id: "effects", label: "Effects", Icon: WandSparkles },
  { id: "more", label: "More", Icon: Ellipsis },
];

/**
 * Left tool rail. Only Media has a panel so far; the others just hide it.
 * Media is a disclosure: it collapses the open panel, or opens it and moves focus into it.
 */
export function ToolRail() {
  const api = useEditorApi();
  const railTool = useEditor((s) => s.railTool);
  const mediaOpen = useMediaOpen();
  const mediaControls = useMediaControls();
  const toggleMedia = () => {
    const s = api.getState();
    if (s.railTool === "media" && isVisible(useLayout.getState().layout, "media")) {
      setMediaCollapsed(true);
      return;
    }
    // Commit first so the panel is visible before focus moves into it.
    flushSync(() => {
      s.setRailTool("media");
      setMediaCollapsed(false);
    });
    (document.getElementById(`collapse-${mediaSide()}`) ?? document.getElementById(MEDIA_COLLAPSE_ID))?.focus();
  };
  return (
    <div className={styles.rail}>
      {TOOLS.map(({ id, label, Icon }) =>
        id === "media" ? (
          <IconButton key={id} id={RAIL_MEDIA_ID} label={label} aria-expanded={mediaOpen} aria-controls={mediaControls} className={styles.disclosure} onClick={toggleMedia}>
            <Icon size={18} aria-hidden />
          </IconButton>
        ) : (
          <IconButton key={id} label={label} aria-pressed={railTool === id} muted={id === "more" && railTool !== id} onClick={() => api.getState().setRailTool(id)}>
            <Icon size={18} aria-hidden />
          </IconButton>
        ),
      )}
    </div>
  );
}
