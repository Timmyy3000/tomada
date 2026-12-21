import { useEffect, useState } from "react";
import { Search } from "lucide-react";
import { Button } from "../../components/Button";
import { OverlayScroll } from "../../components/OverlayScroll";
import { clipName } from "../../domain/clips";
import { DEFAULT_BLUR_RADIUS, effectProblem, effectsOf, FILTERS, newEffectId } from "../../domain/effects";
import { formatCompact } from "../../domain/time";
import { cutOf, defaultSides, newTransitionId, transitionAt, transitionProblem, transitionsOf } from "../../domain/transitions";
import type { Clip, MediaAsset, Project, Transition } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { usePoster } from "../media/posters";
import { formatSeconds } from "../timeline/editMath";
import { isAudioTrack } from "../timeline/trackStyle";
import styles from "./EffectsPanel.module.css";

const TABS = ["Filters", "Transitions", "Motion"] as const;
type Tab = (typeof TABS)[number];

/** Tiles from the approved frames. Blur and Dissolve are worked out; the rest are names, disabled. */
const TILES: Record<Tab, readonly { id: string; name: string; ready: boolean }[]> = {
  Filters: FILTERS,
  Transitions: [
    { id: "dissolve", name: "Dissolve", ready: true },
    ...["Dip to black", "Wipe", "Slide", "Dip to white", "Split"].map((name) => ({ id: name, name, ready: false })),
  ],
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
 * Effects (17A, 17C): pick a filter for the selected clip, or a transition for the cut picked with its +
 * on the timeline. A pick previews in the viewer only; Apply makes it one undoable edit, Cancel saves nothing.
 */
export function EffectsPanel() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project);
  const selected = useEditor((s) => s.selectedClipIds);
  const preview = useEditor((s) => s.effectPreview);
  const selectedCut = useEditor((s) => s.selectedCut);
  const tpreview = useEditor((s) => s.transitionPreview);
  const selectedTransitionId = useEditor((s) => s.selectedTransitionId);
  const [tab, setTab] = useState<Tab>("Filters");
  const [query, setQuery] = useState("");
  const clip = project ? filterTarget(project, selected) : undefined;
  // A preview is for the clip it was picked on. When the target changes (an added clip on a track above,
  // say), it would show with no Apply or Cancel, so it goes, unsaved.
  const stale = !!preview && preview.clipId !== clip?.id;
  useEffect(() => {
    if (stale) api.getState().setEffectPreview(null);
  }, [stale, api]);
  // A + on a cut, or a dissolve picked or just applied, opens Transitions (17C).
  useEffect(() => {
    if (selectedCut || selectedTransitionId) setTab("Transitions");
  }, [selectedCut, selectedTransitionId]);
  if (!project) return null;

  // After Apply the cut's selection becomes its dissolve's: the panel stays on that cut.
  const applied = transitionsOf(project.sequence).find((t) => t.id === selectedTransitionId);
  const on = selectedCut ?? applied;
  const cut = on && cutOf(project.sequence, on.from, on.to);
  const thumbClip = tab === "Transitions" && cut ? project.sequence.clips.find((c) => c.id === cut.from) : clip;
  const asset = thumbClip && project.media.find((m) => m.id === thumbClip.assetId);
  const name = clip ? clipName(project.media, clip, "clip") : "";
  const picked = preview?.label && preview.clipId === clip?.id ? preview : null;
  const pickedCut = tpreview && cut && tpreview.from === cut.from && tpreview.to === cut.to ? tpreview : null;
  const target = tab === "Transitions" ? cut : clip;
  const tiles = TILES[tab].filter((t) => t.name.toLowerCase().includes(query.trim().toLowerCase()));

  const pick = (id: string) => {
    if (id === "blur" && clip) {
      api.getState().setEffectPreview({ clipId: clip.id, effects: [...effectsOf(clip), { id: newEffectId(clip), effect: "blur", radius: DEFAULT_BLUR_RADIUS }], label: "Blur" });
    } else if (id === "dissolve" && cut) {
      const side = defaultSides(project.sequence.fps);
      api.getState().setTransitionPreview({ id: newTransitionId(project.sequence), transition: "dissolve", from: cut.from, to: cut.to, before: side, after: side });
      // The viewer shows the blend at its midpoint: on the timeline, so a source file being previewed gives way.
      if (api.getState().playTarget === "source") api.getState().backToTimeline();
      api.getState().seek(cut.at);
    }
  };
  const cancel = () => {
    api.getState().setEffectPreview(null);
    api.getState().setTransitionPreview(null);
  };
  // Leaving a tab hides its Apply and Cancel, so its preview goes with them, unsaved.
  const switchTab = (next: Tab) => {
    if (next === tab) return;
    if (tab === "Filters") api.getState().setEffectPreview(null);
    if (tab === "Transitions") api.getState().setTransitionPreview(null);
    setTab(next);
  };
  const pressed = (id: string) => (id === "blur" ? picked !== null : id === "dissolve" ? pickedCut !== null || !!(cut && transitionAt(project.sequence, cut.from, cut.to)) : false);

  return (
    <div
      className={styles.panel}
      onKeyDown={(e) => {
        if (e.key === "Escape" && (picked || pickedCut)) {
          e.stopPropagation();
          cancel();
        }
      }}
    >
      <div role="tablist" aria-label="Effect kinds" className={styles.tabs}>
        {TABS.map((t) => (
          <button key={t} type="button" role="tab" aria-selected={t === tab} className={styles.tab} onClick={() => switchTab(t)}>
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
            aria-pressed={t.ready ? pressed(t.id) : undefined}
            aria-disabled={!t.ready || !target || undefined}
            aria-label={t.ready ? undefined : `${t.name}, coming soon`}
            title={t.ready ? (target ? `Preview ${t.name}` : tab === "Transitions" ? "Press + on a cut in the timeline first" : "Select a clip on the timeline first") : `${t.name}: coming soon`}
            onClick={() => t.ready && pick(t.id)}
          >
            <Thumb asset={asset} blur={t.id === "blur"} soon={!t.ready} />
            <span className={styles.tileName}>{t.name}</span>
          </button>
        ))}
        {tiles.length === 0 && <p className={styles.note}>No {tab.toLowerCase()} match “{query.trim()}”.</p>}
      </OverlayScroll>
      <div className={styles.footer}>
        {tab === "Filters" ? (
          <FilterFooter project={project} clip={clip} name={name} picked={picked} onCancel={cancel} />
        ) : tab === "Transitions" ? (
          <TransitionFooter project={project} cut={cut ?? null} picked={pickedCut} onCancel={cancel} />
        ) : (
          <p className={styles.note}>Motion presets are coming next.</p>
        )}
      </div>
    </div>
  );
}

function FilterFooter({ project, clip, name, picked, onCancel }: { project: Project; clip: Clip | undefined; name: string; picked: { effects: { radius: number }[] } | null; onCancel: () => void }) {
  const api = useEditorApi();
  if (!clip) return <p className={styles.note}>Select a clip on the timeline to try a filter on it.</p>;
  if (!picked) return <p className={styles.note}>Pick a filter to preview it on {name}. Only the viewer changes until you apply it.</p>;
  const locked = project.sequence.tracks.find((t) => t.id === clip.trackId)?.locked;
  const full = effectProblem(effectsOf(clip), { type: "addEffect", clipId: clip.id, effect: { id: newEffectId(clip), effect: "blur", radius: DEFAULT_BLUR_RADIUS } });
  const blocked = api.getState().unsupported("addEffect") ?? (locked ? `${name} is on a locked track.` : full);
  const effect = api.getState().effectPreview?.effects.at(-1);
  const radius = picked.effects.at(-1)?.radius ?? DEFAULT_BLUR_RADIUS;
  const apply = async () => {
    // Only the new blur comes from the preview; the rest is the clip as it is now (an edit may have changed it).
    if (!effect || effect.effect !== "blur" || effectsOf(clip).some((e) => e.id === effect.id)) return;
    onCancel();
    await api.getState().edit({ type: "addEffect", clipId: clip.id, effect }, `Applied Blur to ${name}`, `Apply Blur to ${name}`);
  };
  return (
    <>
      <div className={styles.summary}>
        <span>Blur · {radius} px</span>
        <Button variant="quiet" compact onClick={onCancel}>
          Cancel
        </Button>
      </div>
      <Button variant="primary" className={styles.apply} disabled={!!blocked} title={blocked ?? undefined} onClick={() => void apply()}>
        Apply to {name}
      </Button>
      {blocked && <p className={styles.note}>{blocked}</p>}
    </>
  );
}

function TransitionFooter({ project, cut, picked, onCancel }: { project: Project; cut: ReturnType<typeof cutOf> | null; picked: Transition | null; onCancel: () => void }) {
  const api = useEditorApi();
  const { fps } = project.sequence;
  if (!cut) return <p className={styles.note}>Point at a cut between two clips on a picture track and press + to pick a transition for it.</p>;
  const at = formatCompact(cut.at, fps);
  const existing = transitionAt(project.sequence, cut.from, cut.to);
  if (!picked && existing)
    return (
      <>
        <div className={styles.summary}>
          <span>Dissolve · {formatSeconds(existing.before + existing.after, fps)}</span>
        </div>
        <p className={styles.note}>On the cut at {at}. Drag its edges on the timeline, or change it in Properties.</p>
      </>
    );
  if (!picked) return <p className={styles.note}>Pick a transition for the cut at {at}. Only the viewer changes until you apply it.</p>;
  const locked = project.sequence.clips.some((c) => (c.id === cut.from || c.id === cut.to) && project.sequence.tracks.find((t) => t.id === c.trackId)?.locked);
  const blocked = api.getState().unsupported("addTransition") ?? transitionProblem(project.sequence, picked) ?? (locked ? "The cut is on a locked track." : null);
  const apply = async () => {
    onCancel();
    if (await api.getState().edit({ type: "addTransition", transition: picked }, `Added a dissolve at ${at}`, `Add dissolve at ${at}`)) api.getState().selectTransition(picked.id);
  };
  return (
    <>
      <div className={styles.summary}>
        <span>Dissolve · {formatSeconds(picked.before + picked.after, fps)}</span>
        <Button variant="quiet" compact onClick={onCancel}>
          Cancel
        </Button>
      </div>
      <Button variant="primary" className={styles.apply} disabled={!!blocked} title={blocked ?? undefined} onClick={() => void apply()}>
        Apply to cut
      </Button>
      <p className={styles.note}>{blocked ?? `Holds ${picked.before} frames at each edge to keep the cut at ${at}.`}</p>
    </>
  );
}

function Thumb({ asset, blur, soon }: { asset: MediaAsset | undefined; blur: boolean; soon: boolean }) {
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
