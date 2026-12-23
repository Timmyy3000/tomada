import { useEffect, useState } from "react";
import { Search } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { TextField } from "../../components/TextField";
import { DEFAULT_BLUR_RADIUS, effectName, effectProblem, effectsOf, FILTERS, newEffectId } from "../../domain/effects";
import { useEditor, useEditorApi } from "../../state/store";
import { Foot, HeadActions } from "../media/library";
import { showInProperties } from "../properties/parts";
import styles from "./EffectsPanel.module.css";
import { ApplyOrCancel, filterTarget, NotAPicture, OnClip, Poster, Tile, Tool, useDropPreviews, useTarget } from "./parts";

/**
 * Effects (17A) for the selected clip. A pick previews in the viewer only; Apply makes it one undoable edit, Cancel
 * saves nothing. The film's own effect files are named with what is on the clip; Properties turns them on and off.
 */
export function EffectsTool() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project)!;
  const preview = useEditor((s) => s.effectPreview);
  const { clip, name, asset } = useTarget(project);
  const drop = useDropPreviews();
  const [query, setQuery] = useState<string | null>(null);
  // A preview is for the clip it was picked on. When the target changes (an added clip on a track above, say), it
  // would show with no Apply or Cancel, so it goes, unsaved.
  const stale = !!preview && preview.clipId !== clip?.id;
  useEffect(() => {
    if (stale) api.getState().setEffectPreview(null);
  }, [stale, api]);

  const picked = preview?.label && preview.clipId === clip?.id ? preview : null;
  const tiles = FILTERS.filter((f) => f.ready && f.name.toLowerCase().includes((query ?? "").trim().toLowerCase()));
  const names = [...new Set((clip ? effectsOf(clip) : []).filter((e) => !e.bypass).map(effectName))];
  const on = clip ? effectsOf(clip).filter((e) => !e.bypass) : [];
  const selection = useEditor((s) => s.selectedClipIds.length + s.selectedLayerIds.length > 0 && !filterTarget(project, s.selectedClipIds));

  const pick = () => {
    if (!clip) return;
    drop();
    api.getState().setEffectPreview({ clipId: clip.id, effects: [...effectsOf(clip), { id: newEffectId(clip), effect: "blur", radius: DEFAULT_BLUR_RADIUS }], label: "Blur" });
  };
  const foot = () => {
    if (!clip) return null;
    if (!picked)
      return (
        on.length > 0 && (
          <Foot title={`${names.join(", ")} ${names.length === 1 ? "is" : "are"} on`} actions={<Button onClick={() => showInProperties("effects")}>Settings</Button>}>
            <p>Turn it off or change it in Properties.</p>
          </Foot>
        )
      );
    const locked = project.sequence.tracks.find((t) => t.id === clip.trackId)?.locked;
    const full = effectProblem(effectsOf(clip), { type: "addEffect", clipId: clip.id, effect: { id: newEffectId(clip), effect: "blur", radius: DEFAULT_BLUR_RADIUS } });
    const blocked = api.getState().unsupported("addEffect") ?? (locked ? `${name} is on a locked track.` : full);
    const effect = picked.effects.at(-1);
    const apply = async () => {
      // Only the new blur comes from the preview; the rest is the clip as it is now (an edit may have changed it).
      if (!effect || effect.effect !== "blur" || effectsOf(clip).some((e) => e.id === effect.id)) return;
      drop();
      await api.getState().edit({ type: "addEffect", clipId: clip.id, effect }, `Applied Blur to ${name}`, `Apply Blur to ${name}`);
    };
    return (
      <Foot tall title={`Blur · ${effect?.radius ?? DEFAULT_BLUR_RADIUS} px`} actions={<ApplyOrCancel to={name} blocked={blocked} onApply={() => void apply()} onCancel={drop} />}>
        <p>{blocked ?? "Only the viewer shows it until you apply it."}</p>
      </Foot>
    );
  };

  if (selection)
    return (
      <Tool previewing={false}>
        <NotAPicture project={project} tool="Effects work" />
      </Tool>
    );
  return (
    <Tool previewing={!!picked} foot={foot()}>
      <HeadActions>
        <IconButton label={query === null ? "Search effects" : "Close search"} aria-expanded={query !== null} onClick={() => setQuery(query === null ? "" : null)}>
          <Search size={16} aria-hidden />
        </IconButton>
      </HeadActions>
      {query !== null && (
        <TextField
          label="Search effects"
          placeholder="Search effects"
          className={styles.search}
          icon={<Search size={15} />}
          autoFocus
          value={query}
          onChange={(e) => setQuery(e.currentTarget.value)}
          onClear={() => setQuery("")}
          onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), setQuery(null))}
        />
      )}
      {clip ? <OnClip name={name} /> : <p className={styles.lead}>Select a video clip to add one. These show the clip under the playhead.</p>}
      <h3 className={styles.group}>Built in</h3>
      <div className={styles.grid}>
        {tiles.map((t) => (
          <Tile key={t.id} name={t.name} trying={!!picked} on={on.some((e) => e.effect === t.id)} blocked={clip ? undefined : "Select a video clip on the timeline first"} onClick={pick}>
            <Poster asset={asset} className={styles.blurred} />
          </Tile>
        ))}
      </div>
      {tiles.length === 0 && <p className={styles.note}>No effects match “{query?.trim()}”.</p>}
    </Tool>
  );
}
