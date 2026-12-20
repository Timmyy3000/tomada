import { Ellipsis, Film, Music, Type, WandSparkles, type LucideIcon } from "lucide-react";
import { IconButton } from "../../components/Button";
import { useEditor, type RailTool } from "../../state/store";
import styles from "./ToolRail.module.css";

const TOOLS: { id: RailTool; label: string; Icon: LucideIcon }[] = [
  { id: "media", label: "Media", Icon: Film },
  { id: "audio", label: "Audio", Icon: Music },
  { id: "text", label: "Text", Icon: Type },
  { id: "effects", label: "Effects", Icon: WandSparkles },
  { id: "more", label: "More", Icon: Ellipsis },
];

/** Left tool rail. Only Media has a panel so far; the others just hide it. */
export function ToolRail() {
  const railTool = useEditor((s) => s.railTool);
  const setRailTool = useEditor((s) => s.setRailTool);
  return (
    <div className={styles.rail}>
      {TOOLS.map(({ id, label, Icon }) => (
        <IconButton
          key={id}
          label={label}
          aria-pressed={railTool === id}
          muted={id === "more" && railTool !== id}
          onClick={() => setRailTool(id)}
        >
          <Icon size={18} aria-hidden />
        </IconButton>
      ))}
    </div>
  );
}
