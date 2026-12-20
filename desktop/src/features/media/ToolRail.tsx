import { flushSync } from "react-dom";
import { Ellipsis, Film, Music, Type, WandSparkles, type LucideIcon } from "lucide-react";
import { IconButton } from "../../components/Button";
import { useEditor, useEditorApi, type RailTool } from "../../state/store";
import { useLayout } from "../../app/layout/store";
import styles from "./ToolRail.module.css";

/** Ids that tie the rail's Media button to the panel it shows, for aria-controls and focus return. */
export const MEDIA_PANEL_ID = "media-panel";
export const RAIL_MEDIA_ID = "rail-media";
export const MEDIA_COLLAPSE_ID = "media-collapse";

/** The Media panel is on screen when Media is the rail tool and the left column isn't collapsed (layout store). */
export function useMediaOpen() {
  const media = useEditor((s) => s.railTool === "media");
  const collapsed = useLayout((s) => s.layout.left.collapsed);
  return media && !collapsed;
}
export const setMediaCollapsed = (collapsed: boolean) => useLayout.getState().setCollapsed("left", collapsed);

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
  const toggleMedia = () => {
    const s = api.getState();
    if (s.railTool === "media" && !useLayout.getState().layout.left.collapsed) {
      setMediaCollapsed(true);
      return;
    }
    // Commit first so the panel is visible before focus moves into it.
    flushSync(() => {
      s.setRailTool("media");
      setMediaCollapsed(false);
    });
    document.getElementById(MEDIA_COLLAPSE_ID)?.focus();
  };
  return (
    <div className={styles.rail}>
      {TOOLS.map(({ id, label, Icon }) =>
        id === "media" ? (
          <IconButton key={id} id={RAIL_MEDIA_ID} label={label} aria-expanded={mediaOpen} aria-controls={MEDIA_PANEL_ID} className={styles.disclosure} onClick={toggleMedia}>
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
