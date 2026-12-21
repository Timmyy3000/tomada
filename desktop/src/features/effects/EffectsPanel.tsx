import { useEffect, useState } from "react";
import { Search } from "lucide-react";
import { Button } from "../../components/Button";
import { OverlayScroll } from "../../components/OverlayScroll";
import { clipName } from "../../domain/clips";
import { DEFAULT_BLUR_RADIUS, effectProblem, effectsOf, FILTERS, newEffectId } from "../../domain/effects";
import type { Clip, Project } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { usePoster } from "../media/posters";
import { isAudioTrack } from "../timeline/trackStyle";
import styles from "./EffectsPanel.module.css";

const TABS = ["Filters", "Transitions", "Motion"] as const;
type Tab = (typeof TABS)[number];

/** Tiles from the approved frames. Only Blur works in this slice; the rest are names, disabled. */
const TILES: Record<Tab, readonly { id: string; name: string; ready: boolean }[]> = {
  Filters: FILTERS,
  Transitions: ["Dissolve", "Dip to black", "Wipe", "Slide", "Dip to white", "Split"].map((name) => ({ id: name, name, ready: false })),
  Motion: ["Zoom in", "Zoom out", "Rise", "Slide right", "Drop", "Slide left"].map((name) => ({ id: name, name, ready: false })),
};

/**
 * Whether a clip has a picture to filter. Its track decides, not its asset: a video with sound places a
 * sound clip of the same asset on a sound track (L17 review P1).
 */
export function isPictureClip(project: Project, c: Clip): boolean {
  const track = project.sequence.tracks.find((t) => t.id === c.trackId);
  return !c.text && !!track && !isAudioTrack(track);
}

/** The picture clip filters apply to: the top selected clip with media (text and sound clips have no picture to filter). */
export function filterTarget(project: Project, selected: string[]): Clip | undefined {
  const order = new Map(project.sequence.tracks.map((t, i) => [t.id, i]));
  return project.sequence.clips
    .filter((c) => selected.includes(c.id) && isPictureClip(project, c))
    .sort((a, b) => (order.get(a.trackId) ?? 0) - (order.get(b.trackId) ?? 0))[0];
}

/**
 * Effects (17A): pick a filter to preview it in the viewer only, then Apply it to the selected clip as one
 * undoable edit, or Cancel. Nothing is saved until Apply.
 */
export function EffectsPanel() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project);
  const selected = useEditor((s) => s.selectedClipIds);
  const preview = useEditor((s) => s.effectPreview);
  const [tab, setTab] = useState<Tab>("Filters");
  const [query, setQuery] = useState("");
  const clip = project ? filterTarget(project, selected) : undefined;
  // A preview is for the clip it was picked on. When the target changes (an added clip on a track above,
  // say), it would show with no Apply or Cancel, so it goes, unsaved.
  const stale = !!preview && preview.clipId !== clip?.id;
  useEffect(() => {
    if (stale) api.getState().setEffectPreview(null);
  }, [stale, api]);
  if (!project) return null;

  const asset = clip && project.media.find((m) => m.id === clip.assetId);
  const name = clip ? clipName(project.media, clip, "clip") : "";
  const picked = preview?.label && preview.clipId === clip?.id ? preview : null;
  const locked = clip ? project.sequence.tracks.find((t) => t.id === clip.trackId)?.locked : false;
  const full = clip && effectProblem(effectsOf(clip), { type: "addEffect", clipId: clip.id, effect: { id: newEffectId(clip), effect: "blur", radius: DEFAULT_BLUR_RADIUS } });
  const blocked = api.getState().unsupported("addEffect") ?? (locked ? `${name} is on a locked track.` : full || null);
  const tiles = TILES[tab].filter((t) => t.name.toLowerCase().includes(query.trim().toLowerCase()));
  const radius = picked?.effects.at(-1)?.radius ?? DEFAULT_BLUR_RADIUS;

  const pick = (id: string) => {
    if (!clip || id !== "blur") return;
    api.getState().setEffectPreview({ clipId: clip.id, effects: [...effectsOf(clip), { id: newEffectId(clip), effect: "blur", radius: DEFAULT_BLUR_RADIUS }], label: "Blur" });
  };
  const cancel = () => api.getState().setEffectPreview(null);
  const apply = async () => {
    // Only the new blur comes from the preview; the rest is the clip as it is now (an edit may have changed it).
    const effect = picked?.effects.at(-1);
    if (!clip || !effect || effectsOf(clip).some((e) => e.id === effect.id)) return;
    cancel();
    await api.getState().edit({ type: "addEffect", clipId: clip.id, effect }, `Applied Blur to ${name}`, `Apply Blur to ${name}`);
  };

  return (
    <div
      className={styles.panel}
      onKeyDown={(e) => {
        if (e.key === "Escape" && picked) {
          e.stopPropagation();
          cancel();
        }
      }}
    >
      <div role="tablist" aria-label="Effect kinds" className={styles.tabs}>
        {TABS.map((t) => (
          <button key={t} type="button" role="tab" aria-selected={t === tab} className={styles.tab} onClick={() => setTab(t)}>
            {t}
          </button>
        ))}
      </div>
      <div className={styles.search}>
        <Search size={16} aria-hidden className={styles.searchIcon} />
        <input type="search" aria-label={`Search ${tab.toLowerCase()}`} placeholder={`Search ${tab.toLowerCase()}`} value={query} onChange={(e) => setQuery(e.currentTarget.value)} />
      </div>
      <OverlayScroll className={styles.grid} wrapperClassName={styles.gridWrap}>
        {tiles.map((t) => (
          <button
            key={t.id}
            type="button"
            className={styles.tile}
            aria-pressed={t.ready ? picked !== null && t.id === "blur" : undefined}
            aria-disabled={!t.ready || !clip || undefined}
            aria-label={t.ready ? undefined : `${t.name}, coming soon`}
            title={t.ready ? (clip ? `Preview ${t.name} on ${name}` : "Select a clip on the timeline first") : `${t.name}: coming soon`}
            onClick={() => t.ready && pick(t.id)}
          >
            <Thumb asset={asset} blur={t.id === "blur"} soon={!t.ready} />
            <span className={styles.tileName}>{t.name}</span>
          </button>
        ))}
        {tiles.length === 0 && <p className={styles.note}>No {tab.toLowerCase()} match “{query.trim()}”.</p>}
      </OverlayScroll>
      <div className={styles.footer}>
        {!clip ? (
          <p className={styles.note}>Select a clip on the timeline to try a filter on it.</p>
        ) : picked ? (
          <>
            <div className={styles.summary}>
              <span>Blur · {radius} px</span>
              <Button variant="quiet" compact onClick={cancel}>
                Cancel
              </Button>
            </div>
            <Button variant="primary" className={styles.apply} disabled={!!blocked} title={blocked ?? undefined} onClick={() => void apply()}>
              Apply to {name}
            </Button>
            {blocked && <p className={styles.note}>{blocked}</p>}
          </>
        ) : (
          <p className={styles.note}>Pick a filter to preview it on {name}. Only the viewer changes until you apply it.</p>
        )}
      </div>
    </div>
  );
}

function Thumb({ asset, blur, soon }: { asset: Parameters<typeof usePoster>[0]; blur: boolean; soon: boolean }) {
  const poster = usePoster(asset);
  return (
    <span className={styles.thumb} data-blur={blur || undefined}>
      {poster.state === "ready" && <img src={poster.url} alt="" />}
      {soon && (
        <span className={styles.soon} aria-hidden>
          Coming soon
        </span>
      )}
    </span>
  );
}
