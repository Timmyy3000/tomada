import { clipName } from "../../domain/clips";
import { timelineCommands, type TimelineCommand } from "./commands";
import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type CSSProperties,
  type HTMLAttributes,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
  type RefObject,
} from "react";
import {
  ArrowLeftFromLine,
  ArrowRightFromLine,
  Ellipsis,
  MousePointer2,
  Eye,
  EyeOff,
  FoldHorizontal,
  Lock,
  Magnet,
  Plus,
  Scissors,
  SlidersVertical,
  Trash2,
  Volume2,
  VolumeX,
  Rows3,
  ZoomIn,
  ZoomOut,
  Film,
  AudioLines,
  Ban,
  GripVertical,
} from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { beginItemDrag, useDropZone, useItemDrag, type DragItem, type Verdict } from "../../app/dnd/itemDrag";
import { clipEnd, isAudible, removeTrackBlocked, sequenceDuration, staleSolo, withLinked, type EditOp } from "../../domain/edits";
import { levelsOf } from "../../domain/mix";
import { formatCompact, formatRuler, formatTimecode } from "../../domain/time";
import type { Clip, Frames, Id, MediaAsset, Project, Track, TrackRole } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { useLayout } from "../../app/layout/store";
import {
  clampTrim,
  landingText,
  moveDelta,
  moveLabel,
  MAX_ROWS_PER_KIND,
  nearestSnap,
  nextRow,
  placementConsequence,
  planInsert,
  planMove,
  rowKind,
  snapTargets,
  ripplePlan,
  splitPlan,
  trimDelta,
  trimLabel,
  trimReadout,
  type DragContext,
  type MovePlan,
  type Placement,
  type RippleKind,
  type RowKind,
  type SnapTarget,
} from "./editMath";
import {
  DEFAULT_PANEL_WIDTH,
  MAX_ZOOM,
  RULER_HEIGHT,
  rulerSteps,
  scrollForZoom,
  sliderToZoom,
  snapThresholdFrames,
  tickLabelLeft,
  timelineScale,
  timeToX,
  TRACK_AREA_LEFT,
  TRACK_AREA_RIGHT_INSET,
  trimZoneWidth,
  xToTime,
  zoomToSlider,
  scrollTo,
  fitRows,
  ROW_SCALE,
  tallRow,
} from "./timelineMath";
import { CORNER_INSET, OverlayScroll } from "../../components/OverlayScroll";
import { RoleIcon, TrackMenu } from "./TrackMenu";
import { clipColor, colorVar, defaultRole, isAudioTrack, rangeReadout, ROLE_LABEL, rulerPickRange } from "./trackStyle";
import styles from "./Timeline.module.css";
import { ClipThumb } from "./ClipThumb";
import { soundLayout, Waveform } from "./Waveform";
import { GainLine } from "./GainLine";
import { UnplayableMark } from "../media/UnplayableMark";
import { ClipFxBadge } from "../effects/ClipFxBadge";
import { CutTransitionOverlay } from "../effects/CutTransitionOverlay";
import { CaptionLane, CC_LANE } from "./CaptionLane";
import { KeyLanes, KeyLanesToggle, keyLanesHeight } from "../keyframes/KeyLanes";
import { inView, useViewport } from "./viewport";
import { LAYER_ROW, LayerRows, useLayerRows } from "./LayerRows";
import { track } from "./track";
import { shiftBy } from "../../domain/layerEdits";
import { barsFor, groupsOf } from "../../domain/layers";

const ROW_GAP = 6;
/** A reorder ghost (32 px) at a valid gap ends this far above the rule's centre: its bottom 4 px clear of the line (22H2). */
const GHOST_ABOVE_RULE = 36;
/**
 * Toolbar widths (px) below which the zoom slider, then the secondary actions (Mixer among them), leave the row
 * (before the Mixer button and the 0045 tools: 541 and 465 px needed; the Mixer button adds MIXER_BUTTON, the
 * Selection tool, Q, W and the divider TOOLS).
 */
const MIXER_BUTTON = 80;
const TOOLS = 121;
export const TOOLBAR_FULL = 560 + MIXER_BUTTON + TOOLS;
/** With the row height slider too: it is the first to go. */
const TOOLBAR_ROWS = TOOLBAR_FULL + 74;
export const TOOLBAR_NO_SLIDER = 480 + MIXER_BUTTON + TOOLS;
/** Space under the last row (10D bottom inset). */
const CONTENT_BOTTOM = 12;
/** Top of the playhead shaft in the ruler band; its 10 px cap sits 8 px above, at y 2. */
const PLAYHEAD_TOP = 10;
/** Row heights from 10D: title 30, picture 44, sound 36. */
const usualHeight = (t: Track) => (isAudioTrack(t) ? 36 : t.role === "title" ? 30 : 44);
const isTyping = (el: EventTarget | null) =>
  el instanceof HTMLElement && (el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName));

/** "0:12:00" — minutes, seconds, frames. */
const formatShort = (f: Frames, fps: number) => {
  const r = Math.round(fps);
  const total = Math.floor(Math.max(0, f) / r);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}:${String(Math.max(0, f) % r).padStart(2, "0")}`;
};

function namesOf(project: Project, ids: Id[]): string[] {
  const names = new Set<string>();
  for (const c of project.sequence.clips) if (ids.includes(c.id)) names.add(clipName(project.media, c));
  return [...names];
}
const who = (names: string[]) => (names.length === 1 ? names[0]! : `${names.length} clips`);

type Drag =
  /** `plan` is where everything lands (rows to create included); nothing is committed until the drop. */
  | { kind: "move"; ids: Id[]; draggedId: Id; delta: Frames; snap: SnapTarget | null; plan: MovePlan | null }
  | { kind: "trim"; clipId: Id; partners: Id[]; edge: "start" | "end"; delta: Frames; snap: SnapTarget | null }
  | { kind: "range"; start: Frames; end: Frames };

interface Slot {
  /** The hovered row ("new" for a ghost row, undefined for the default row); the drop re-plans from it. */
  target: Id | "new" | undefined;
  start: Frames;
  duration: Frames;
  label: string;
  consequence: string | null;
  placement: Extract<Placement, { ok: true }>;
}

/** Row under the pointer: a track id, "new" for a ghost row of `kind`, or undefined. */
function rowAtPoint(x: number, y: number, kind: RowKind): Id | "new" | undefined {
  const el = document.elementFromPoint?.(x, y)?.closest<HTMLElement>("[data-track-id]");
  if (!el) return undefined;
  if (el.dataset.ghost !== undefined) return el.dataset.kind === kind ? "new" : undefined;
  return el.dataset.trackId;
}

/** Landing and "Shows over …" for a planned move, read from the would-be sequence. */
function moveReadout(project: Project, plan: MovePlan, draggedId: Id): string {
  if (!plan.ok) return plan.reason;
  const seq = project.sequence;
  const dragged = seq.clips.find((c) => c.id === draggedId);
  if (!dragged) return "";
  const kindOf = (c: Clip) => rowKind(seq.tracks.find((t) => t.id === c.trackId)!);
  const moving = Object.keys(plan.placement.rows);
  const partner = seq.clips.find((c) => c.id !== dragged.id && moving.includes(c.id) && c.linkId && c.linkId === dragged.linkId && kindOf(c) !== kindOf(dragged));
  const picture = kindOf(dragged) === "picture" ? dragged : partner;
  const sound = kindOf(dragged) === "sound" ? dragged : partner;
  const rowsChanged = Object.keys(plan.tracks).length > 0;
  const landing = rowsChanged ? landingText(plan.placement, { picture: picture && plan.placement.rows[picture.id], sound: sound && plan.placement.rows[sound.id] }) : "";
  const consequence = picture
    ? placementConsequence({ ...seq, tracks: plan.placement.tracks }, project.media, plan.placement.rows[picture.id]!, picture.start + plan.delta, clipEnd(picture) + plan.delta, moving)
    : null;
  return [landing, consequence].filter(Boolean).join(" · ");
}

/**
 * Proportional digits as designed, in a box sized by an invisible all-zero copy
 * ("0" is DM Sans's widest digit), so the toolbar never shifts as the time runs.
 */
/** "value / total" at a steady width. The font's "1" is narrow: the slack goes after the total, never before "/" (10D). */
function Steady({ value, total }: { value: string; total: string }) {
  return (
    <span className={styles.steady}>
      <span aria-hidden className={styles.sizer}>
        {`${value} / ${total}`.replace(/\d/g, "0")}
      </span>
      <span>
        {value} <span className={styles.muted}>/ {total}</span>
      </span>
    </span>
  );
}

export function Timeline() {
  const project = useEditor((s) => s.project);
  if (!project) return null;
  return <TimelineBody project={project} />;
}

/*
 * The playhead moves every frame while playing. Only what shows it reads the frame (the playhead, the timecode, the
 * ruler labels beside it); the rest of the timeline, every clip and waveform, doesn't render on a tick.
 */
function Playhead({
  ppf,
  scroller,
  style,
  children,
  ...rest
}: { ppf: number; scroller: RefObject<HTMLElement | null>; style: CSSProperties; children?: ReactNode } & HTMLAttributes<HTMLDivElement>) {
  const x = useEditor((s) => TRACK_AREA_LEFT + timeToX(s.frame, ppf));
  // Scrolled past, the playhead sat under the sticky track headers and its cap showed as a red sliver at their edge:
  // it shows only over the lanes in view. Reads the scroll itself, so scrolling renders the playhead, not the timeline.
  const left = useSyncExternalStore(
    useCallback(
      (change: () => void) => {
        const el = scroller.current;
        el?.addEventListener("scroll", change, { passive: true });
        return () => el?.removeEventListener("scroll", change);
      },
      [scroller],
    ),
    () => scroller.current?.scrollLeft ?? 0,
  );
  const view = scroller.current?.clientWidth;
  const outside = x < left + TRACK_AREA_LEFT || (view !== undefined && view > 0 && x > left + view);
  return (
    <div className={styles.playhead} style={{ ...style, left: 0, transform: `translateX(${x - 1}px)`, ...(outside ? { visibility: "hidden" } : {}) }} data-outside={outside || undefined} {...rest}>
      {children}
    </div>
  );
}

function PlayheadTimecode({ fps, duration }: { fps: number; duration: Frames }) {
  const frame = useEditor((s) => s.frame);
  return <Steady value={formatTimecode(frame, fps)} total={formatTimecode(duration, fps)} />;
}

/** Whether a ripple at the playhead can run, and why not. */
type Allowed = { ok: boolean; reason?: string };

/** A ruler label, moved aside when the playhead is on it: it renders only when its own place changes. */
function TickLabel({ x, ppf, end, children }: { x: number; ppf: number; end: number; children: ReactNode }) {
  const left = useEditor((s) => tickLabelLeft(x, timeToX(s.frame, ppf), end));
  return (
    <span className={styles.tickLabel} style={{ left }}>
      {children}
    </span>
  );
}

function TimelineBody({ project }: { project: Project }) {
  const api = useEditorApi();
  const selected = useEditor((s) => s.selectedClipIds);
  const zoom = useEditor((s) => s.zoom);
  const tool = useEditor((s) => s.tool);
  const mixerOpen = useEditor((s) => s.mixerOpen);
  const toggleMixer = () => {
    api.getState().setMixerOpen(!mixerOpen);
    if (!mixerOpen) useLayout.getState().setCollapsed("right", false);
  };
  const snapping = useEditor((s) => s.snapping);
  const playing = useEditor((s) => s.playing);
  const playTarget = useEditor((s) => s.playTarget);
  const picking = useEditor((s) => s.picking);
  // 17G: tracks whose keyframe lanes are open take their room in the row layout.
  const keyLanes = useEditor((s) => s.keyLanes);
  /** 22H: a track being dragged by its grip. `y` is the pointer in row coordinates; `gap` the insertion gap among its kind. */
  const [reorder, setReorder] = useState<{ id: Id; y: number; gap: number | null; valid: boolean; origin: number } | null>(null);
  /** The last track move, said to screen readers. */
  const [moved, setMoved] = useState("");
  const reordering = reorder !== null;
  useEffect(() => {
    if (!reordering) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      setReorder(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [reordering]);

  const rootRef = useRef<HTMLDivElement>(null);
  const scrollerRef = useRef<HTMLDivElement>(null);
  const [panelWidth, setPanelWidth] = useState(DEFAULT_PANEL_WIDTH);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [range, setRange] = useState<{ start: Frames; end: Frames } | null>(null);
  const [slot, setSlot] = useState<Slot | null>(null);
  const [rejectTrack, setRejectTrack] = useState<Id | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  /** The sound row whose link to the picture row above shows as a chain (either role icon hovered or focused). */
  const [linkHover, setLinkHover] = useState<Id | null>(null);
  const [trackMenu, setTrackMenu] = useState<Id | null>(null);
  const roleButtons = useRef(new Map<Id, HTMLButtonElement>());
  const trackMenuAnchor = useRef<HTMLButtonElement | null>(null);
  const [pickDrag, setPickDrag] = useState<{ start: Frames; end: Frames } | null>(null);
  /** Files from the OS hovering: where they would go once imported. */
  const [fileSlot, setFileSlot] = useState<{ start: Frames; rowId: Id | null; label: string } | null>(null);
  /** Dropped files being imported, shown where they will land. */
  const [pending, setPending] = useState<{ key: number; start: Frames; rowId: Id | null; label: string }[]>([]);
  const pendingKey = useRef(0);

  const seq = project.sequence;
  const fps = seq.fps;
  const duration = sequenceDuration(seq);
  const layerRows = useLayerRows(seq);
  const rowScale = useEditor((s) => s.rowScale);
  const rowHeight = (t: Track) => tallRow(usualHeight(t), rowScale);
  const layerRow = tallRow(LAYER_ROW, rowScale);
  const scale = timelineScale(panelWidth, duration, zoom, fps);
  // Toolbar overflow (decision 10): one row; the zoom slider goes first, then Q, W, Delete, Fit and the zoom
  // buttons move into More. The tools, Snap and the time always stay.
  const noSlider = panelWidth < TOOLBAR_FULL;
  const noRowSlider = panelWidth < TOOLBAR_ROWS;
  const compactTools = panelWidth < TOOLBAR_NO_SLIDER;
  const ppf = scale.pxPerFrame;
  const fit = zoom <= 1;
  const closest = zoom >= MAX_ZOOM;
  const maxFrame = Math.max(duration, scale.fitFrames) * 4;
  const scaleRef = useRef(scale);
  scaleRef.current = scale;

  // The scroller's inner width drives the Fit scale. Overlay scrollbars take no
  // layout space, but in forced-colors mode the native bars stay, so a vertical
  // bar (and any border) is taken off: offsetWidth - clientWidth, both whole
  // pixels, 0 in jsdom. Flooring the fractional rect keeps the content inside.
  useLayoutEffect(() => {
    const el = scrollerRef.current;
    if (!el) return;
    const measure = () => {
      const w = Math.floor(el.getBoundingClientRect().width) - (el.offsetWidth - el.clientWidth);
      if (w > 0) setPanelWidth((prev) => (prev === w ? prev : w));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Zoom anchor (decision 11): under the pointer for Ctrl+wheel, else the visible playhead, else the left time.
  const prevPpf = useRef(ppf);
  const zoomPointer = useRef<number | undefined>(undefined);
  const zoomedScroll = () => {
    const el = scrollerRef.current;
    if (!el || prevPpf.current === ppf) return undefined;
    return scrollForZoom({
      frame: api.getState().frame,
      prevPxPerFrame: prevPpf.current,
      nextPxPerFrame: ppf,
      prevScroll: el.scrollLeft,
      viewport: scale.usable,
      contentWidth: scale.contentWidth,
      pointer: zoomPointer.current,
    });
  };
  // Only the rows, clips and ticks in view are drawn: a film can have hundreds of each.
  const nextScroll = zoomedScroll();
  const view = useViewport(scrollerRef, nextScroll);
  useLayoutEffect(() => {
    // Worked out before the page changed: reading the scroll here would lay the timeline out once more.
    const to = nextScroll;
    if (to !== undefined) scrollerRef.current!.scrollLeft = to;
    zoomPointer.current = undefined;
    prevPpf.current = ppf;
  }, [api, ppf, scale.usable, scale.contentWidth]); // eslint-disable-line react-hooks/exhaustive-deps

  // Follow the playhead while playing when zoomed in (subscribed, so a tick renders nothing here).
  useEffect(() => {
    if (!playing || zoom === 1) return;
    const follow = (frame: Frames) => {
      const el = scrollerRef.current;
      if (!el) return;
      const x = timeToX(frame, ppf);
      if (x < el.scrollLeft || x > el.scrollLeft + scale.usable) el.scrollLeft = Math.max(0, x - scale.usable * 0.1);
    };
    follow(api.getState().frame);
    return api.subscribe((s, prev) => {
      if (s.frame !== prev.frame) follow(s.frame);
    });
  }, [api, playing, zoom, ppf, scale.usable]);

  // Ctrl/Cmd + wheel zooms, Alt + wheel makes the rows taller and shorter (needs a non-passive listener).
  const rowPointer = useRef(0);
  const fitNow = useRef(() => {});
  useEffect(() => {
    const el = scrollerRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      const s = api.getState();
      if (e.altKey && !e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        rowPointer.current = e.clientY - el.getBoundingClientRect().top - RULER_HEIGHT;
        return s.setRowScale(s.rowScale * Math.exp(-e.deltaY * 0.0015));
      }
      if (!(e.ctrlKey || e.metaKey)) return;
      e.preventDefault();
      const before = s.zoom;
      s.setZoom(s.zoom * Math.exp(-e.deltaY * 0.0015));
      // Only a wheel that changed the zoom anchors at the pointer. At a limit nothing re-lays out to clear the
      // anchor, and the next button, slider or Fit zoom would use this stale mouse x (decision 11).
      if (api.getState().zoom !== before) zoomPointer.current = e.clientX - el.getBoundingClientRect().left - TRACK_AREA_LEFT;
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [api]);

  const ctx = (): DragContext => {
    const s = api.getState();
    return { seq: s.project!.sequence, media: s.project!.media, playhead: s.frame, snapping: s.snapping, threshold: snapThresholdFrames(scaleRef.current.pxPerFrame) };
  };

  /* Commands */

  const split = useCallback(async () => {
    const s = api.getState();
    if (!s.project) return;
    const plan = splitPlan(s.project.sequence, s.selectedClipIds, s.frame);
    if (plan.ids.length === 0) return s.notify(plan.reason ?? "Nothing to split.");
    const skipped = plan.skipped.length ? ` · skipped locked ${plan.skipped.map((t) => t.ref).join(" and ")}` : "";
    await s.edit(
      { type: "split", clipIds: plan.ids, at: s.frame },
      `Split ${who(namesOf(s.project, plan.ids))} at ${formatCompact(s.frame, s.project.sequence.fps)}${skipped}`,
      `Split ${who(namesOf(s.project, plan.ids))}`,
    );
  }, [api]);

  /** Ctrl+Shift+K: every clip under the playhead on an unlocked track, whatever is selected. */
  const splitAll = useCallback(async () => {
    const s = api.getState();
    if (!s.project) return;
    const plan = splitPlan(s.project.sequence, [], s.frame);
    if (plan.ids.length === 0) return s.notify(plan.reason ?? "Nothing to split.");
    await s.edit({ type: "split", clipIds: plan.ids, at: s.frame }, `Split ${who(namesOf(s.project, plan.ids))} at ${formatCompact(s.frame, s.project.sequence.fps)}`, `Split ${who(namesOf(s.project, plan.ids))}`);
  }, [api]);

  /**
   * Q / W / Shift+Delete (13E): one undoable batch, then the playhead parks at the join. One at a time: a second
   * ripple planned while the first is in flight would be planned from the state before it, and over-trim or
   * over-shift once both land.
   */
  const rippling = useRef(false);
  const ripple = useCallback(
    async (kind: RippleKind) => {
      const s = api.getState();
      if (!s.project || rippling.current) return;
      const plan = ripplePlan(s.project.sequence, kind, s.frame, s.selectedClipIds, s.project.media);
      if (!plan.ok) return s.notify(plan.reason);
      const names = who(namesOf(s.project, plan.ids));
      const [done, doing] =
        kind === "start" ? [`Trimmed the start of ${names} to the playhead`, `Trim start of ${names}`] : kind === "end" ? [`Trimmed the end of ${names} to the playhead`, `Trim end of ${names}`] : [`Ripple deleted ${names}`, `Ripple delete ${names}`];
      rippling.current = true;
      try {
        if (!(await s.edit(plan.op, done, doing))) return;
      } finally {
        rippling.current = false;
      }
      s.seek(plan.join);
      if (kind === "delete") s.selectClips([]);
    },
    [api],
  );

  // 10D: a finished clip volume drag. Stable, so clips don't render again for it.
  const onGain = useCallback((op: EditOp, label: string) => void api.getState().edit(op, label), [api]);
  const remove = useCallback(async () => {
    const s = api.getState();
    if (!s.project) return;
    // A selected caption (one selection at a time): Delete removes it and leaves a gap, unless its track is locked.
    const track = s.project.sequence.captions;
    const cue = s.selectedCueId ? track?.cues.find((c) => c.id === s.selectedCueId) : undefined;
    if (cue && !track!.locked) {
      const when = formatCompact(cue.start, s.project.sequence.fps);
      if (await s.edit({ type: "removeCue", cueId: cue.id }, `Deleted the caption at ${when}`, "Delete caption")) s.selectCue(null);
      return;
    }
    const layers = (s.project.sequence.layers ?? []).filter((l) => s.selectedLayerIds.includes(l.id) && !l.locked);
    if (layers.length) {
      const bar = barsFor(groupsOf(s.project.sequence.layers!, s.project.sequence.fps), s.selectedLayerIds)?.at(-1);
      const name = bar?.label ?? `${layers.length} layers`;
      // A group with a locked layer in it can't go as one: what isn't locked does.
      const group = layers.length === bar?.layers.length ? bar.group : undefined;
      await s.edit({ type: "removeLayers", ids: layers.map((l) => l.id), group }, `Deleted ${name}`, `Delete ${name}`);
      return;
    }
    if (s.selectedClipIds.length === 0) return;
    const locked = new Set(s.project.sequence.tracks.filter((t) => t.locked).map((t) => t.id));
    const ids = s.project.sequence.clips.filter((c) => s.selectedClipIds.includes(c.id) && !locked.has(c.trackId)).map((c) => c.id);
    if (ids.length === 0) return;
    await s.edit({ type: "delete", clipIds: ids }, `Deleted ${who(namesOf(s.project, ids))}`, `Delete ${who(namesOf(s.project, ids))}`);
    s.selectClips([]);
  }, [api]);

  const nudge = useCallback(
    async (dir: number) => {
      const s = api.getState();
      const bar = s.selectedLayerIds.length ? barsFor(groupsOf(s.project?.sequence.layers ?? [], s.project?.sequence.fps ?? 30), s.selectedLayerIds)?.at(-1) : undefined;
      if (bar && !bar.layers.some((l) => l.locked)) {
        const by = shiftBy(bar, dir);
        if (by) await s.edit({ type: "layers", ids: s.selectedLayerIds, group: bar.group, act: { do: "shift", by } }, moveLabel([bar.label], by, s.project!.sequence.fps), `Move ${bar.label}`);
        return;
      }
      if (!s.project || s.selectedClipIds.length === 0) return;
      // Frame nudges ignore snapping.
      const { delta } = moveDelta({ ...ctx(), snapping: false }, s.selectedClipIds, dir);
      if (delta === 0) return;
      // One clip or linked pair nudged into a neighbour goes to a free row like any move; a wider selection is refused.
      const plan = planMove(s.project.sequence, s.selectedClipIds, delta, undefined, s.project.media);
      if (!plan.ok) return s.notify(plan.reason);
      const first = Object.values(plan.tracks)[0];
      const to = first ? plan.placement.tracks.find((t) => t.id === first) : undefined;
      await s.edit(plan.op, moveLabel(namesOf(s.project, s.selectedClipIds), delta, s.project.sequence.fps, to), `Move ${who(namesOf(s.project, s.selectedClipIds))}`);
    },
    [api],
  );

  // Picking: Esc anywhere cancels, before any other handler can clear the
  // selection, move the playhead or touch the draft.
  useEffect(() => {
    if (!picking) return;
    setTrackMenu(null);
    const onKey = (e: KeyboardEvent) => {
      // In a text field (the composer) Esc is the field's own: it cancels picking there.
      if (e.key !== "Escape" || isTyping(e.target)) return;
      e.preventDefault();
      e.stopPropagation();
      setPickDrag(null);
      api.getState().cancelPick();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [api, picking]);

  // Timeline keys (decision 0045: Premiere's, CapCut's only where Premiere leaves a key free) work when focus is in
  // the timeline or nowhere in particular. Ctrl+Z/Y are the shell's; J/K/L, F and the Source's I/O are the viewer's.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isTyping(e.target) || e.defaultPrevented || api.getState().picking) return;
      const active = document.activeElement;
      const inside = !!active && !!rootRef.current?.contains(active);
      if (!inside && active && active !== document.body) return;
      const s = api.getState();
      const k = e.key.toLowerCase();
      const arrow = e.key === "ArrowLeft" ? -1 : e.key === "ArrowRight" ? 1 : 0;
      // A held edit key acts once; arrows (step, nudge) and zoom repeat on purpose. Keys this handler doesn't
      // act on (Tab, ArrowUp/Down, PageUp/Down, Home/End) are never touched, so they repeat as usual.
      const repeatable = arrow !== 0 || e.key === "=" || e.key === "+" || e.key === "-";
      const run = (f: () => unknown) => {
        e.preventDefault();
        if (e.repeat && !repeatable) return;
        void f();
      };
      if (e.ctrlKey || e.metaKey) {
        if (e.altKey) return;
        if (k === "k" || k === "b") run(e.shiftKey ? splitAll : split);
        else if (k === "a" && !e.shiftKey) run(() => s.project && s.selectClips(s.project.sequence.clips.map((c) => c.id)));
        else if (e.key === "=" || e.key === "+") run(() => s.setZoom(s.zoom * 2));
        else if (e.key === "-") run(() => s.setZoom(s.zoom / 2));
        return;
      }
      if (e.altKey) {
        if (arrow) run(() => nudge(arrow * (e.shiftKey ? 5 : 1)));
        else if (e.key === "Backspace" && !e.shiftKey) run(() => ripple("delete"));
        return;
      }
      if (e.key === "Delete" || e.key === "Backspace") run(e.shiftKey && e.key === "Delete" ? () => ripple("delete") : remove);
      else if (e.shiftKey) {
        if (k === "z") run(() => s.setZoom(1));
      } else if (k === "q" || k === "w") run(() => ripple(k === "q" ? "start" : "end"));
      else if (k === "v" || k === "c") run(() => s.setTool(k === "v" ? "select" : "razor"));
      else if (k === "s") run(() => s.toggleSnapping());
      else if (e.key === "=" || e.key === "+") run(() => s.setZoom(s.zoom * 2));
      else if (e.key === "-") run(() => s.setZoom(s.zoom / 2));
      else if (e.key === "\\") run(() => s.setZoom(1));
      else if (arrow) run(() => s.step(arrow));
      else if ((k === "i" || k === "o") && s.playTarget === "timeline") run(() => mark(k === "i" ? "in" : "out", s.frame));
      else if (inside && e.key === "Escape" && range) setRange(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [api, split, splitAll, remove, nudge, ripple, range]);

  useEffect(() => {
    Object.assign(timelineCommands, { split, splitAll, trimStart: () => ripple("start"), trimEnd: () => ripple("end"), rippleDelete: () => ripple("delete") });
    return () => {
      for (const k of Object.keys(timelineCommands)) delete timelineCommands[k as TimelineCommand];
    };
  }, [split, splitAll, ripple]);

  /** I / O on the timeline: set the marked range's start or end at the playhead, keeping the other end. */
  const mark = (edge: "in" | "out", at: Frames) =>
    setRange((r) => {
      const start = edge === "in" ? at : (r?.start ?? 0);
      const end = edge === "out" ? at : Math.max(r?.end ?? 0, at + 1);
      return end > start ? { start, end } : edge === "in" ? { start, end: start + 1 } : null;
    });

  /* Pointer interactions */

  const frameAtClient = (clientX: number) => {
    const lane = rootRef.current?.querySelector<HTMLElement>("[data-time-area]");
    const left = lane?.getBoundingClientRect().left ?? 0;
    return xToTime(clientX - left, scaleRef.current.pxPerFrame, maxFrame);
  };

  const seekTimeline = (f: Frames) => {
    const s = api.getState();
    if (s.playTarget === "source") s.backToTimeline();
    api.getState().seek(f);
  };

  const onRulerPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const at = frameAtClient(e.clientX);
    if (api.getState().picking) {
      // Picking: a drag across the ruler picks a range; a plain click does nothing.
      const startX = e.clientX;
      let end = at;
      let px = 0;
      track(
        (ev) => {
          end = frameAtClient(ev.clientX);
          px = Math.abs(ev.clientX - startX);
          setPickDrag(px >= 3 ? { start: at, end } : null);
        },
        () => {
          setPickDrag(null);
          const target = rulerPickRange(at, end, fps, px);
          if (target && api.getState().picking) api.getState().completePick(target);
        },
        () => setPickDrag(null),
      );
      return;
    }
    if (e.shiftKey) {
      // Shift-drag marks a range that can be dragged to the Agent composer.
      setRange(null);
      setDrag({ kind: "range", start: at, end: at });
      let end = at;
      track(
        (ev) => {
          end = frameAtClient(ev.clientX);
          setDrag({ kind: "range", start: at, end });
        },
        () => {
          setDrag(null);
          if (Math.abs(end - at) >= 1) setRange({ start: Math.min(at, end), end: Math.max(at, end) });
        },
        () => setDrag(null),
      );
      return;
    }
    setRange(null);
    seekTimeline(at);
    track((ev) => api.getState().seek(frameAtClient(ev.clientX)), () => {}, () => {});
  };

  const onPlayheadPointerDown = (e: ReactPointerEvent<HTMLElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    if (api.getState().picking) return;
    if (api.getState().playTarget === "source") api.getState().backToTimeline();
    track((ev) => api.getState().seek(frameAtClient(ev.clientX)), () => {}, () => {});
  };

  /** Picking a clip adds a reference; it never selects, moves or trims. Locked tracks can be picked. */
  const pickClip = (clip: Clip) => {
    const s = api.getState();
    const p = s.project!;
    const t = p.sequence.tracks.find((x) => x.id === clip.trackId);
    const name = clipName(p.media, clip);
    s.completePick({ kind: "clip", clipId: clip.id, label: name, trackRef: t?.ref ?? "", start: clip.start, end: clipEnd(clip) });
  };

  const onClipPointerDown = (e: ReactPointerEvent<HTMLElement>, clip: Clip) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    const s = api.getState();
    if (s.picking) {
      e.preventDefault();
      pickClip(clip);
      return;
    }
    const p = s.project!;
    if (s.tool === "razor" && !e.altKey) {
      // The razor cuts the clip (and its linked partner) where it was clicked; the selection is left alone.
      e.preventDefault();
      const at = frameAtClient(e.clientX);
      const plan = splitPlan(p.sequence, [clip.id], at);
      if (plan.ids.length === 0) return s.notify(plan.reason ?? "Nothing to split there.");
      void s.edit({ type: "split", clipIds: plan.ids, at }, `Split ${who(namesOf(p, plan.ids))} at ${formatCompact(at, p.sequence.fps)}`, `Split ${who(namesOf(p, plan.ids))}`);
      return;
    }
    const additive = e.shiftKey || e.ctrlKey || e.metaKey;
    // Selecting a linked clip selects its partner; Alt picks the one clip.
    const group = e.altKey ? [clip.id] : withLinked(p.sequence, [clip.id]);
    if (additive) {
      if (s.selectedClipIds.includes(clip.id)) s.selectClips(s.selectedClipIds.filter((id) => !group.includes(id)));
      else s.selectClips(group, true);
      return;
    }
    if (!s.selectedClipIds.includes(clip.id)) s.selectClips(group);
    if (e.altKey) return; // Alt-drag is a reference drag (ClipView starts it).
    const trackOf = (id: Id) => p.sequence.tracks.find((t) => t.id === id);
    if (trackOf(clip.trackId)?.locked) return;
    const ids = api.getState().selectedClipIds.filter((id) => {
      const c = p.sequence.clips.find((x) => x.id === id);
      return c && !trackOf(c.trackId)?.locked;
    });
    const kind = rowKind(trackOf(clip.trackId)!);
    // Only one clip or a linked picture + sound follows the pointer to another row. A wider selection
    // keeps its rows, and planMove refuses it when a clip would land on one that is not moving.
    const linked = withLinked(p.sequence, [clip.id]);
    const canChangeTrack = ids.every((id) => linked.includes(id));
    const startX = e.clientX;
    const startY = e.clientY;
    let moved = false;
    let current: Extract<Drag, { kind: "move" }> = { kind: "move", ids, draggedId: clip.id, delta: 0, snap: null, plan: null };
    track(
      (ev) => {
        if (!moved && Math.abs(ev.clientX - startX) < 3 && Math.abs(ev.clientY - startY) < 3) return;
        moved = true;
        const raw = Math.round((ev.clientX - startX) / scaleRef.current.pxPerFrame);
        const { delta, snap } = moveDelta(ctx(), ids, raw);
        // Picture goes to the hovered video row, sound to the hovered audio row; the partner keeps sync.
        const target = canChangeTrack ? rowAtPoint(ev.clientX, ev.clientY, kind) : undefined;
        const plan = planMove(api.getState().project!.sequence, ids, delta, { clipId: clip.id, target }, p.media);
        current = { kind: "move", ids, draggedId: clip.id, delta, snap, plan };
        setDrag(current);
      },
      () => {
        setDrag(null);
        const plan = current.plan;
        if (!moved || !plan) return;
        if (!plan.ok) {
          api.getState().notify(plan.reason);
          return;
        }
        if (!plan.changed) return;
        const toId = plan.tracks[clip.id];
        const to = toId ? plan.placement.tracks.find((t) => t.id === toId) : undefined;
        void api.getState().edit(plan.op, moveLabel(namesOf(p, ids), plan.delta, p.sequence.fps, to), `Move ${who(namesOf(p, ids))}`);
      },
      () => setDrag(null),
    );
  };

  const onTrimPointerDown = (e: ReactPointerEvent<HTMLElement>, clip: Clip, edge: "start" | "end") => {
    if (e.button !== 0) return;
    // An additive press (Shift, Ctrl, Cmd) means the clip, not its edge: let it reach the clip.
    // Alt stays on the edge: it trims this clip without its linked partner. Alt reference drags start from the body.
    if (e.shiftKey || e.ctrlKey || e.metaKey) return;
    e.preventDefault();
    e.stopPropagation();
    const p = api.getState().project!;
    // An edge press selects the clip as a body press would, then trims; a click without movement just selects.
    if (e.altKey) api.getState().selectClips([clip.id]);
    else if (!api.getState().selectedClipIds.includes(clip.id)) api.getState().selectClips(withLinked(p.sequence, [clip.id]));
    const asset = p.media.find((m) => m.id === clip.assetId);
    // A clip without a file (a title) has no source to run out of, as in applyEdit.
    const assetDur = asset?.duration ?? Number.MAX_SAFE_INTEGER;
    // Linked picture and sound trim together unless Alt is held.
    const partners = e.altKey ? [] : withLinked(p.sequence, [clip.id]).filter((id) => id !== clip.id);
    const startX = e.clientX;
    let current: Extract<Drag, { kind: "trim" }> = { kind: "trim", clipId: clip.id, partners, edge, delta: 0, snap: null };
    setDrag(current);
    track(
      (ev) => {
        const raw = Math.round((ev.clientX - startX) / scaleRef.current.pxPerFrame);
        const { delta, snap } = trimDelta(ctx(), clip, edge, raw, assetDur);
        current = { ...current, delta, snap };
        setDrag(current);
      },
      () => {
        setDrag(null);
        if (current.delta === 0) return;
        const label = trimLabel(clipName(p.media, clip), edge, current.delta, p.sequence.fps);
        void (async () => {
          const s = api.getState();
          await s.edit(
            { type: "batch", ops: [clip.id, ...partners].map((id) => ({ type: "trim" as const, clipId: id, edge, delta: current.delta })) },
            label,
            `Trim ${clipName(p.media, clip)}`,
          );
        })();
      },
      () => setDrag(null),
    );
  };

  /* Drops: Media items and files from the OS, as pointer drags (see app/dnd/itemDrag.ts) */

  /** Time and row under a viewport point. Over the ruler or below the rows the row is left to the placement rules. */
  const dropPoint = (x: number, y: number, kind: RowKind | null) => {
    const el = document.elementFromPoint?.(x, y)?.closest<HTMLElement>("[data-track-id]") ?? null;
    const rowId = el?.dataset.trackId ?? null;
    let target: Id | "new" | undefined;
    let wrongGhost: RowKind | null = null;
    if (el?.dataset.ghost !== undefined) {
      if (kind && el?.dataset.kind === kind) target = "new";
      else if (kind) wrongGhost = el!.dataset.kind as RowKind;
    } else if (rowId) target = rowId;
    // On the empty timeline (one bed, no rows) everything lands at the start.
    const start = api.getState().project!.sequence.clips.length === 0 ? 0 : frameAtClient(x);
    return { start, rowId, target, wrongGhost };
  };

  /** Where a Media item would land at a point: the same rules the drop commits with. Pure: no state is set. */
  const planAssetAt = (asset: MediaAsset, x: number, y: number) => {
    const s = api.getState();
    const p = s.project!;
    const dur = Math.max(1, asset.duration);
    const kind: RowKind = asset.kind === "audio" ? "sound" : "picture";
    const pt = dropPoint(x, y, kind);
    let start = pt.start;
    let snap: SnapTarget | null = null;
    if (s.snapping) {
      const hit = nearestSnap([start, start + dur], snapTargets(p.sequence, p.media, [], s.frame), snapThresholdFrames(scaleRef.current.pxPerFrame));
      if (hit && start + hit.offset >= 0) {
        start += hit.offset;
        snap = hit.target;
      }
    }
    const placement: Placement = pt.wrongGhost
      ? { ok: false, reason: `That new track is for ${pt.wrongGhost === "picture" ? "video" : "audio"}. Drop ${asset.name} on ${kind === "picture" ? "a video" : "an audio"} track.` }
      : planInsert(p.sequence, asset, start, dur, pt.target);
    return { asset, dur, start, snap, target: pt.target, rowId: pt.rowId, placement };
  };

  const hoverAsset = (asset: MediaAsset, x: number, y: number): Verdict => {
    const plan = planAssetAt(asset, x, y);
    const { placement, start, dur, snap, target } = plan;
    if (!placement.ok) {
      setSlot(null);
      setRejectTrack(plan.rowId);
      return { ok: false, reason: placement.reason };
    }
    setRejectTrack(null);
    const p = api.getState().project!;
    const where = landingText(placement, { picture: placement.rows.picture, sound: placement.rows.sound });
    const label = `${snap ? snap.label : "Places"} · ${formatShort(start, fps)} – ${formatShort(start + dur, fps)} · ${where.replace(/^Lands on /, "")}`;
    const pictureRow = placement.rows.picture;
    const consequence = pictureRow ? placementConsequence({ ...p.sequence, tracks: placement.tracks }, p.media, pictureRow, start, start + dur) : null;
    const key = (x: Slot | null) => (x ? `${x.target}|${x.start}|${x.label}|${x.placement.tracks.length}` : "");
    const next: Slot = { target, start, duration: dur, label, consequence, placement };
    setSlot((cur) => (key(cur) === key(next) ? cur : next));
    return { ok: true };
  };

  const hoverFiles = (paths: string[], x: number, y: number): Verdict => {
    const p = api.getState().project!;
    const pt = dropPoint(x, y, null);
    const row = pt.rowId ? p.sequence.tracks.find((t) => t.id === pt.rowId) : undefined;
    if (row?.locked) {
      setFileSlot(null);
      setRejectTrack(row.id);
      return { ok: false, reason: `${row.ref} is locked.` };
    }
    setRejectTrack(null);
    const what = paths.length === 1 ? (paths[0]!.split(/[\\/]/).pop() ?? "1 file") : paths.length ? `${paths.length} files` : "the files";
    const label = `Imports ${what} and places ${paths.length > 1 ? "them" : "it"} at ${formatShort(pt.start, fps)}${row ? ` on ${row.ref}` : ""}`;
    setFileSlot((cur) => (cur && cur.start === pt.start && cur.rowId === (row?.id ?? null) && cur.label === label ? cur : { start: pt.start, rowId: row?.id ?? null, label }));
    return { ok: true };
  };

  const clearDropPreview = () => {
    setSlot(null);
    setFileSlot(null);
    setRejectTrack(null);
  };

  const dropFiles = async (paths: string[], x: number, y: number) => {
    const pt = dropPoint(x, y, null);
    const s = api.getState();
    const row = pt.rowId ? s.project!.sequence.tracks.find((t) => t.id === pt.rowId) : undefined;
    if (row?.locked) return s.notify(`Nothing placed: ${row.ref} is locked.`);
    // Shown at once where the files will land, while they import.
    const key = ++pendingKey.current;
    const label = `Importing ${paths.length === 1 ? "1 file" : `${paths.length} files`}…`;
    setPending((cur) => [...cur, { key, start: pt.start, rowId: row?.id ?? null, label }]);
    try {
      await s.dropFilesOnTimeline(paths, pt.start, row && !isGhost(row) ? row.id : undefined);
    } finally {
      setPending((cur) => cur.filter((x) => x.key !== key));
    }
  };

  useDropZone("timeline", {
    over: (item: DragItem, x, y) => {
      if (api.getState().picking) return null;
      if (item.kind === "files") return hoverFiles(item.paths, x, y);
      if (item.kind !== "asset") return null;
      const asset = api.getState().project?.media.find((m) => m.id === item.assetId);
      if (!asset) return { ok: false, reason: "That media item is no longer in this project." };
      return hoverAsset(asset, x, y);
    },
    leave: clearDropPreview,
    drop: (item: DragItem, x, y) => {
      clearDropPreview();
      const s = api.getState();
      if (s.picking) return;
      if (item.kind === "files") return void dropFiles(item.paths, x, y);
      if (item.kind !== "asset") return;
      const asset = s.project?.media.find((m) => m.id === item.assetId);
      if (!asset) return s.notify("That media item is no longer in this project.");
      // Planned again from the release point, never from hover state a render may not have caught up with.
      const plan = planAssetAt(asset, x, y);
      if (!plan.placement.ok) return s.notify(plan.placement.reason);
      // The one insert path (store.insertMedia): re-planned against the sequence when its turn comes.
      void s.insertMedia(asset.id, { start: plan.start, duration: plan.dur, ...(plan.target !== undefined ? { target: plan.target } : {}) });
    },
  });

  /* Track header actions */

  const toggleTrack = (t: Track, key: "hidden" | "muted" | "locked" | "soloed") => {
    // A stale stored solo (see Track.storedSolo): a click clears it in the engine.
    if (key === "soloed" && staleSolo(t)) {
      void api.getState().edit({ type: "track", trackId: t.id, patch: { soloed: false } }, `Cleared the stored solo on ${t.ref}`, `Clear the stored solo on ${t.ref}`);
      return;
    }
    const on = !t[key];
    const verb =
      key === "hidden" ? (on ? "Hid" : "Showed") : key === "muted" ? (on ? "Muted" : "Unmuted") : key === "soloed" ? (on ? "Soloed" : "Stopped soloing") : on ? "Locked" : "Unlocked";
    const doing =
      key === "hidden" ? (on ? "Hide" : "Show") : key === "muted" ? (on ? "Mute" : "Unmute") : key === "soloed" ? (on ? "Solo" : "Stop soloing") : on ? "Lock" : "Unlock";
    void api.getState().edit({ type: "track", trackId: t.id, patch: { [key]: on } }, `${verb} ${t.ref}`, `${doing} ${t.ref}`);
  };

  /*
   * Role and colour are labels for people and the agent. Changing them never
   * changes the mix, compositing or the rendered video; only clip tints and the
   * header icon follow.
   */
  const setRole = (t: Track, role: TrackRole) =>
    void api.getState().edit({ type: "track", trackId: t.id, patch: { role } }, `Set ${t.ref} role to ${ROLE_LABEL[role]}`, `Set ${t.ref} role`);
  const setColor = (t: Track, color: Track["color"]) =>
    void api.getState().edit({ type: "track", trackId: t.id, patch: { color } }, `Set ${t.ref} colour to ${color ?? "automatic"}`, `Set ${t.ref} colour`);
  const resetTrack = (t: Track) => {
    const role = defaultRole(t);
    if (t.role === role && t.color === null) return;
    void api.getState().edit({ type: "track", trackId: t.id, patch: { role, color: null } }, `Reset ${t.ref} to automatic`, `Reset ${t.ref}`);
  };

  const onRoleClick = (t: Track) => {
    if (api.getState().picking) {
      api.getState().completePick({ kind: "track", trackId: t.id, label: t.ref });
      return;
    }
    trackMenuAnchor.current = roleButtons.current.get(t.id) ?? null;
    setTrackMenu((cur) => (cur === t.id ? null : t.id));
  };
  const closeTrackMenu = useCallback(() => setTrackMenu(null), []);

  /* Add track (the "Tracks +" corner): an empty row, one edit, one undo. */
  const addTrack = (kind: RowKind) => {
    setAddOpen(false);
    const s = api.getState();
    if (!s.project) return;
    const noun = kind === "picture" ? "video" : "audio";
    if (s.project.sequence.tracks.filter((t) => rowKind(t) === kind).length >= MAX_ROWS_PER_KIND) {
      return s.notify(`${MAX_ROWS_PER_KIND} ${noun} tracks is the limit.`);
    }
    const row = nextRow(s.project.sequence.tracks, kind);
    void s.edit({ type: "addTrack", track: row.track, index: row.index }, `Added ${noun} track ${row.track.ref}`, `Add ${row.track.ref}`);
  };

  /* Delete track: one edit, one undo. */
  const deleteTrackInfo = (t: Track) => {
    const p = api.getState().project!;
    const count = p.sequence.clips.filter((c) => c.trackId === t.id).length;
    const clips = `${count} clip${count === 1 ? "" : "s"}`;
    return {
      label: count === 0 ? "Delete track" : `Delete track and ${clips}`,
      done: count === 0 ? `Deleted ${t.ref}` : `Deleted ${t.ref} and ${clips}`,
      undo: `Delete ${t.ref}`,
      reason: removeTrackBlocked(p.sequence, t.id) ?? api.getState().unsupportedEdit({ type: "removeTrack", trackId: t.id }),
    };
  };
  const deleteTrack = async (t: Track) => {
    const info = deleteTrackInfo(t);
    if (info.reason) return;
    const order = api.getState().project!.sequence.tracks.map((x) => x.id);
    const at = order.indexOf(t.id);
    setTrackMenu(null);
    await api.getState().edit({ type: "removeTrack", trackId: t.id }, info.done, info.undo);
    // Keep focus in the timeline: the next track's role icon, or the one above.
    const next = order[at + 1] ?? order[at - 1];
    if (next) roleButtons.current.get(next)?.focus();
  };

  /* Geometry with live drag preview */

  const geom = (c: Clip) => {
    let start = c.start;
    let dur = c.duration;
    let trackId = c.trackId;
    if (drag?.kind === "move" && drag.ids.includes(c.id)) {
      if (drag.plan?.ok) {
        start += drag.plan.delta;
        trackId = drag.plan.placement.rows[c.id] ?? trackId;
      } else start += drag.delta;
    } else if (drag?.kind === "trim" && (drag.clipId === c.id || drag.partners.includes(c.id))) {
      const asset = project.media.find((m) => m.id === c.assetId);
      const d = clampTrim(c, drag.edge, drag.delta, asset?.duration ?? Number.MAX_SAFE_INTEGER);
      if (drag.edge === "start") {
        start += d;
        dur -= d;
      } else dur += d;
    }
    return { start, dur, trackId };
  };

  // While a drag or drop previews new rows, they are drawn as ghost rows; nothing exists until the drop.
  const preview = drag?.kind === "move" && drag.plan?.ok ? drag.plan.placement : slot?.placement;
  // The same rows are the same list, or every header would be drawn again with each move of the pointer.
  const tracks = preview && (preview.tracks.length !== seq.tracks.length || preview.tracks.some((t, i) => t !== seq.tracks[i])) ? preview.tracks : seq.tracks;
  const real = useMemo(() => new Set(seq.tracks.map((t) => t.id)), [seq.tracks]);
  const isGhost = (t: Track) => !real.has(t.id);
  const slotRows = slot ? Object.values(slot.placement.rows) : [];
  const dragged = drag?.kind === "move" ? seq.clips.find((c) => c.id === drag.draggedId) : undefined;
  const moveText = drag?.kind === "move" && drag.plan && dragged ? moveReadout(project, drag.plan, drag.draggedId) : "";
  // 18C: captions sit in their own lane above the tracks once there are any.
  const ccLane = !!seq.captions?.cues.length && seq.clips.length > 0;
  let y = RULER_HEIGHT + (ccLane ? CC_LANE + ROW_GAP : 0);
  // Text and graphics: over every clip above the tracks, or under a video track just below its row, as they are drawn.
  const layersTop = y;
  y += layerRows.over.length * (layerRow + ROW_GAP);
  const layersBelow: { track: number; top: number }[] = [];
  const rowTop = new Map<Id, number>();
  // A row and its open keyframe lanes: what the next row starts below.
  const extent = (t: Track) => rowHeight(t) + keyLanesHeight(seq, t, keyLanes);
  // Under video track n are the layers put below it. One with no clips has no row: they go where it would be.
  const waiting = [...layerRows.below.keys()].sort((a, b) => b - a);
  const placeBelow = (track: number) => {
    while (waiting.length && waiting[0]! >= track) {
      const at = waiting.shift()!;
      layersBelow.push({ track: at, top: y });
      y += layerRows.below.get(at)!.length * (layerRow + ROW_GAP);
    }
  };
  for (const t of tracks) {
    const number = /^V(\d+)$/.exec(t.ref);
    // Those under a higher track first, then the track, then those under it.
    if (number) placeBelow(Number(number[1]));
    else if (isAudioTrack(t)) placeBelow(-Infinity);
    rowTop.set(t.id, y);
    y += extent(t) + ROW_GAP;
    if (number) placeBelow(Number(number[1]) - 1);
  }
  placeBelow(-Infinity);
  const lastRowBottom = y - ROW_GAP;

  // Selected in the viewer: its row, and its bar when none of that is in view, come into view.
  const reveals = useEditor((s) => s.reveals);
  useLayoutEffect(() => {
    const el = scrollerRef.current;
    if (!reveals || !el?.clientHeight) return;
    const s = api.getState();
    const ids = s.selectedLayerIds;
    let found: { top: number; height: number; start: Frames; end: Frames } | undefined;
    for (const { rows, top } of [{ rows: layerRows.over, top: layersTop }, ...layersBelow.map((b) => ({ rows: layerRows.below.get(b.track)!, top: b.top }))]) {
      rows.forEach((row, i) => {
        const bar = row.bars.find((b) => ids.length > 0 && b.layers.length === ids.length && b.layers.every((l) => ids.includes(l.id)));
        if (bar) found = { top: top + i * (layerRow + ROW_GAP), height: layerRow, start: bar.start, end: bar.end };
      });
    }
    // Its picture, before the sound linked to it.
    const clip = seq.clips.filter((c) => s.selectedClipIds.includes(c.id)).sort((a, b) => (rowTop.get(a.trackId) ?? 0) - (rowTop.get(b.trackId) ?? 0))[0];
    const track = clip && tracks.find((t) => t.id === clip.trackId);
    if (clip && track) found = { top: rowTop.get(track.id)!, height: rowHeight(track), start: clip.start, end: clip.start + clip.duration };
    if (!found) return;
    el.scrollTop = scrollTo(el.scrollTop, el.clientHeight - RULER_HEIGHT, found.top - RULER_HEIGHT, found.top - RULER_HEIGHT + found.height, ROW_GAP);
    const [x0, x1, wide] = [timeToX(found.start, ppf), timeToX(found.end, ppf), el.clientWidth - TRACK_AREA_LEFT];
    if (x1 <= el.scrollLeft || x0 >= el.scrollLeft + wide) el.scrollLeft = Math.max(0, x0 - wide / 3);
  }, [reveals]); // eslint-disable-line react-hooks/exhaustive-deps

  /*
   * 22H track reorder: a track moves among the tracks of its own kind (pictures or sound), by its grip or by
   * Alt+Up/Down on the focused grip. One edit per drop or key press; Escape cancels a drag.
   */
  const kindRows = (t: Track) => tracks.filter((x) => !isGhost(x) && isAudioTrack(x) === isAudioTrack(t));
  const trackName = (t: Track) => `${ROLE_LABEL[t.role]} track`;
  const moveTrackTo = async (t: Track, position: number) => {
    const rows = kindRows(t);
    const from = rows.findIndex((x) => x.id === t.id);
    const target = rows[position];
    if (from < 0 || !target || position === from) return false;
    const where = `position ${position + 1} of ${rows.length}`;
    const ok = await api.getState().edit({ type: "moveTrack", trackId: t.id, to: target.id }, `Moved ${trackName(t)} to ${where}`, `Move ${trackName(t)}`);
    if (ok) setMoved(`${trackName(t)} moved to ${where}`);
    return ok;
  };
  /** Where a grip drag at row y would land: the gap among its kind's rows, null for no change; invalid over the other kind. */
  const reorderGap = (t: Track, at: number): { gap: number | null; valid: boolean } => {
    const rows = kindRows(t);
    const first = rows[0]!;
    const last = rows[rows.length - 1]!;
    const valid = isAudioTrack(t) ? at >= rowTop.get(first.id)! - ROW_GAP : at <= rowTop.get(last.id)! + extent(last) + ROW_GAP;
    if (!valid) return { gap: null, valid };
    const gap = rows.filter((x) => rowTop.get(x.id)! + rowHeight(x) / 2 < at).length;
    const from = rows.findIndex((x) => x.id === t.id);
    return { gap: gap === from || gap === from + 1 ? null : gap, valid };
  };
  const reorderRuleY = (t: Track, gap: number) => {
    const rows = kindRows(t);
    const above = rows[gap - 1];
    return above ? rowTop.get(above.id)! + extent(above) + ROW_GAP / 2 : rowTop.get(rows[0]!.id)! - ROW_GAP / 2;
  };
  const reorderTrack = reorder ? tracks.find((t) => t.id === reorder.id) : undefined;
  // Empty timeline (decisions 05 and 07): no rows and no playhead, one bed to import or drop into.
  const empty = duration === 0 && !preview;
  // A picture row directly above a sound row holding its linked sound shows a link between their role icons (10D).
  const linkUp = useMemo(() => {
    const links = new Map<Id, Id>();
    tracks.forEach((t, i) => {
      const up = tracks[i - 1];
      if (!up || !isAudioTrack(t) || isAudioTrack(up)) return;
      const pairs = seq.clips.some((c) => c.trackId === up.id && c.linkId && seq.clips.some((d) => d.trackId === t.id && d.linkId === c.linkId));
      if (pairs) links.set(t.id, up.id);
    });
    return links;
  }, [tracks, seq.clips]);
  const linkKey = (id: Id) => (linkUp.has(id) ? id : ([...linkUp].find(([, upper]) => upper === id)?.[0] ?? null));
  const contentHeight = lastRowBottom + CONTENT_BOTTOM;
  // The row under the pointer stays under it as the rows change height.
  const wasTall = useRef({ rowScale, contentHeight });
  useLayoutEffect(() => {
    const el = scrollerRef.current;
    const was = wasTall.current;
    wasTall.current = { rowScale, contentHeight };
    if (!el || was.rowScale === rowScale) return;
    el.scrollTop = (el.scrollTop + rowPointer.current) * ((contentHeight - RULER_HEIGHT) / (was.contentHeight - RULER_HEIGHT)) - rowPointer.current;
    rowPointer.current = 0;
  }, [rowScale, contentHeight]);
  /** All rows in view at once, as tall as that allows. */
  const fitRowsToView = () => {
    const usual = [...tracks.map(usualHeight), ...[layerRows.over, ...layerRows.below.values()].flatMap((rows) => rows.map(() => LAYER_ROW))];
    const now = [...tracks.map(rowHeight), ...usual.slice(tracks.length).map(() => layerRow)].reduce((a, b) => a + b, 0);
    api.getState().setRowScale(fitRows(usual, (scrollerRef.current?.clientHeight ?? 0) - (contentHeight - now)));
  };
  fitNow.current = fitRowsToView;
  const steps = rulerSteps(ppf * fps);
  const majorTicks: number[] = [];
  const minorTicks: number[] = [];
  const endSec = scale.contentWidth / (ppf * fps);
  const perSec = ppf * fps;
  const firstTick = Math.max(0, Math.floor(view.x0 / perSec / steps.minor));
  const lastSec = Math.min(endSec + 1e-6, view.x1 / perSec);
  for (let n = firstTick; n * steps.minor <= lastSec; n++) {
    const sec = n * steps.minor;
    const isMajor = Math.abs(sec / steps.major - Math.round(sec / steps.major)) < 1e-6;
    (isMajor ? majorTicks : minorTicks).push(sec);
  }

  // What the playhead allows: worked out on each tick, but the timeline renders only when one of them changes.
  // It goes through every clip four times, so once per frame of the film, not once per render: a drag or a zoom has many.
  const allowedAt = useMemo(() => {
    let frame = -1;
    let said = "";
    return (at: Frames) => {
      if (at === frame) return said;
      const split = splitPlan(seq, selected, at);
      const plan = (kind: "start" | "end" | "delete") => {
        const p = ripplePlan(seq, kind, at, selected, project.media);
        return p.ok ? { ok: true } : { ok: false, reason: p.reason };
      };
      frame = at;
      return (said = JSON.stringify([{ n: split.ids.length, reason: split.reason }, plan("start"), plan("end"), plan("delete")]));
    };
  }, [seq, selected, project.media]);
  const atPlayhead = useEditor((s) => allowedAt(s.frame));
  const [splitNow, trimStart, trimEnd, rippleDelete] = useMemo(
    () => JSON.parse(atPlayhead) as [{ n: number; reason: string | null }, Allowed, Allowed, Allowed],
    [atPlayhead],
  );
  const menu = (f: () => unknown) => {
    setMenuOpen(false);
    void f();
  };
  // Delete needs an editable selection: something selected on an unlocked track (decision 15).
  const editable = seq.clips.some((c) => selected.includes(c.id) && !seq.tracks.find((t) => t.id === c.trackId)?.locked);
  const layerPicked = useEditor((s) => s.selectedLayerIds.length > 0 && !!s.project?.sequence.layers?.some((l) => !l.locked && s.selectedLayerIds.includes(l.id)));
  const canDelete = layerPicked || (editable && api.getState().unsupported("delete") === null);
  const trimClip = drag?.kind === "trim" ? seq.clips.find((c) => c.id === drag.clipId) : undefined;
  const trimAsset = trimClip ? project.media.find((m) => m.id === trimClip.assetId) : undefined;
  const liveRange = drag?.kind === "range" ? { start: Math.min(drag.start, drag.end), end: Math.max(drag.start, drag.end) } : range;
  const snapLine = drag && drag.kind !== "range" ? drag.snap?.frame : undefined;
  const X = (f: Frames) => TRACK_AREA_LEFT + timeToX(f, ppf);

  // Drawn wherever they are: rows and clips being dragged, focused or with their menu open.
  const focused = document.activeElement instanceof HTMLElement && rootRef.current?.contains(document.activeElement) ? document.activeElement : null;
  const held = drag?.kind === "move" ? drag.draggedId : drag?.kind === "trim" ? drag.clipId : undefined;
  const clipsOn = new Map<Id, Clip[]>();
  for (const c of seq.clips) {
    const id = geom(c).trackId;
    const row = clipsOn.get(id);
    if (row) row.push(c);
    else clipsOn.set(id, [c]);
  }
  const heldClip = held && seq.clips.find((c) => c.id === held);
  const pinned = new Set([focused?.closest<HTMLElement>("[data-track-id]")?.dataset.trackId, reorder?.id, trackMenu, heldClip && heldClip.trackId, heldClip && geom(heldClip).trackId]);
  const handlers = useRef<ClipHandlers>(NO_HANDLERS);
  handlers.current = {
    down: onClipPointerDown,
    trim: onTrimPointerDown,
    select: (c) => (api.getState().picking ? pickClip(c) : api.getState().selectClips(withLinked(seq, [c.id]))),
    gain: onGain,
  };
  const assets = useMemo(() => new Map(project.media.map((m) => [m.id, m])), [project.media]);

  return (
    <div ref={rootRef} className={styles.root} data-dragging={drag?.kind ?? undefined} data-picking={picking ? "" : undefined} data-tool={tool}>
      {picking && (
        <div className={styles.pickHint} role="status">
          <span>Pick a clip or drag a range · Esc to cancel</span>
          <button type="button" className={styles.pickCancel} onClick={() => api.getState().cancelPick()}>
            Cancel
          </button>
        </div>
      )}
      {/* Zooming step by step changes none of this but the slider, which follows the zoom itself. */}
      <Keep deps={[seq, selected, tool, trimStart, trimEnd, rippleDelete, splitNow, canDelete, snapping, fps, duration, compactTools, noSlider, noRowSlider, mixerOpen, menuOpen, fit, closest, playing, playTarget, picking, range]}>
        {() => (
          <div className={styles.toolbar} role="toolbar" aria-label="Timeline tools">
            <div className={styles.group}>
              <IconButton label="Selection tool" title="Selection tool  V" aria-keyshortcuts="V" aria-pressed={tool === "select"} onClick={() => api.getState().setTool("select")}>
                <MousePointer2 size={16} />
              </IconButton>
              <IconButton
                label="Razor tool"
                title={api.getState().unsupported("split") ?? "Razor tool: click a clip to split it  C"}
                aria-keyshortcuts="C"
                aria-pressed={tool === "razor"}
                disabled={api.getState().unsupported("split") !== null}
                onClick={() => api.getState().setTool("razor")}
              >
                <Scissors size={16} />
              </IconButton>
              <span className={styles.divider} aria-hidden />
              {!compactTools && (
                <>
                  <IconButton label="Trim start to playhead" title={trimStart.ok ? "Trim start to playhead  Q" : trimStart.reason} aria-keyshortcuts="Q" disabled={!trimStart.ok} onClick={() => void ripple("start")}>
                    <ArrowRightFromLine size={16} />
                  </IconButton>
                  <IconButton label="Trim end to playhead" title={trimEnd.ok ? "Trim end to playhead  W" : trimEnd.reason} aria-keyshortcuts="W" disabled={!trimEnd.ok} onClick={() => void ripple("end")}>
                    <ArrowLeftFromLine size={16} />
                  </IconButton>
                  <IconButton
                    label="Delete selection"
                    title={api.getState().unsupported("delete") ?? "Delete selection  Delete"}
                    aria-keyshortcuts="Delete"
                    disabled={!canDelete}
                    onClick={() => void remove()}
                  >
                    <Trash2 size={16} />
                  </IconButton>
                </>
              )}
              <IconButton label="Snapping" title="Snap to edges and playhead  S" aria-keyshortcuts="S" aria-pressed={snapping} onClick={() => api.getState().toggleSnapping()}>
                <Magnet size={16} />
              </IconButton>
              <span className={styles.timecode} aria-live="off">
                <PlayheadTimecode fps={fps} duration={duration} />
              </span>
              {playTarget === "source" && <span className={styles.note}>Viewer is on Source</span>}
            </div>
            <div className={styles.group}>
              {!compactTools && (
                <>
                  <Button variant="quiet" compact className={styles.mixerButton} aria-pressed={mixerOpen} title={mixerOpen ? "Close the Audio mixer" : "Open the Audio mixer"} onClick={toggleMixer}>
                    <SlidersVertical size={16} aria-hidden /> Mixer
                  </Button>
                  <IconButton label="Fit to width" title="Fit whole cut  \" aria-keyshortcuts="\ Shift+Z" aria-pressed={fit} onClick={() => api.getState().setZoom(1)}>
                    <FoldHorizontal size={16} />
                  </IconButton>
                  <IconButton label="Zoom out" title="Zoom out  -" aria-keyshortcuts="-" disabled={fit} onClick={() => api.getState().setZoom(api.getState().zoom / 2)}>
                    <ZoomOut size={16} />
                  </IconButton>
                </>
              )}
              {!noSlider && (
                <ZoomSlider />
              )}
              {!noRowSlider && <RowSlider onFit={() => fitNow.current()} />}
              {!compactTools && (
                <IconButton label="Zoom in" title="Zoom in  =" aria-keyshortcuts="=" disabled={closest} onClick={() => api.getState().setZoom(api.getState().zoom * 2)}>
                  <ZoomIn size={16} />
                </IconButton>
              )}
              <Popover
                open={menuOpen}
                onClose={() => setMenuOpen(false)}
                label="Timeline options"
                placement="above"
                align="end"
                trigger={
                  <IconButton label="More timeline options" data-popover-trigger aria-expanded={menuOpen} onClick={() => setMenuOpen((o) => !o)}>
                    <Ellipsis size={16} />
                  </IconButton>
                }
              >
                <div className={styles.menu}>
                  {compactTools && (
                    <>
                      <button type="button" className={styles.menuRow} disabled={!trimStart.ok} onClick={() => menu(() => ripple("start"))}>
                        Trim start to playhead <kbd className={styles.kbd}>Q</kbd>
                      </button>
                      <button type="button" className={styles.menuRow} disabled={!trimEnd.ok} onClick={() => menu(() => ripple("end"))}>
                        Trim end to playhead <kbd className={styles.kbd}>W</kbd>
                      </button>
                      <button type="button" className={styles.menuRow} disabled={!canDelete} onClick={() => menu(remove)}>
                        Delete selection <kbd className={styles.kbd}>Delete</kbd>
                      </button>
                      <button type="button" className={styles.menuRow} disabled={closest} onClick={() => api.getState().setZoom(api.getState().zoom * 2)}>
                        Zoom in
                      </button>
                      <button type="button" className={styles.menuRow} disabled={fit} onClick={() => api.getState().setZoom(api.getState().zoom / 2)}>
                        Zoom out
                      </button>
                      <button
                        type="button"
                        className={styles.menuRow}
                        aria-pressed={mixerOpen}
                        onClick={() => {
                          setMenuOpen(false);
                          toggleMixer();
                        }}
                      >
                        {mixerOpen ? "Close Audio mixer" : "Audio mixer"}
                      </button>
                    </>
                  )}
                  <button type="button" className={styles.menuRow} disabled={!rippleDelete.ok} title={rippleDelete.ok ? undefined : rippleDelete.reason} onClick={() => menu(() => ripple("delete"))}>
                    Ripple delete <kbd className={styles.kbd}>Shift+Delete</kbd>
                  </button>
                  <button
                    type="button"
                    className={styles.menuRow}
                    disabled={splitNow.n === 0 || api.getState().unsupported("split") !== null}
                    title={api.getState().unsupported("split") ?? splitNow.reason ?? undefined}
                    onClick={() => menu(split)}
                  >
                    Split at playhead <kbd className={styles.kbd}>Ctrl+K</kbd>
                  </button>
                  <button type="button" className={styles.menuRow} onClick={() => menu(() => api.getState().setZoom(1))}>
                    Fit whole cut <kbd className={styles.kbd}>\</kbd>
                  </button>
                  <button type="button" className={styles.menuRow} aria-pressed={snapping} onClick={() => api.getState().toggleSnapping()}>
                    {snapping ? "Turn snapping off" : "Turn snapping on"} <kbd className={styles.kbd}>S</kbd>
                  </button>
                </div>
              </Popover>
            </div>
          </div>
        )}
      </Keep>

      <OverlayScroll
        axis="both"
        viewportRef={scrollerRef}
        className={styles.scroller}
        wrapperClassName={styles.scrollWrap}
        insets={{ top: RULER_HEIGHT - CORNER_INSET, left: TRACK_AREA_LEFT - CORNER_INSET }}
        data-testid="timeline-scroller"
        data-drop-zone="timeline"
        data-timeline-scroller
      >
        <div className={styles.content} style={{ width: TRACK_AREA_LEFT + scale.contentWidth + TRACK_AREA_RIGHT_INSET, height: contentHeight }} data-timeline-content>
          {/* Ruler band: sticky to the top of the scroller, so only the rows scroll vertically.
              It spans the full content width, so it still scrolls sideways with the lanes. */}
          <div className={styles.rulerBand} data-ruler-band>
            <div className={styles.rulerCover} style={{ width: TRACK_AREA_LEFT }}>
              <span className={styles.tracksLabel} aria-hidden>
                Tracks
              </span>
              {/* Empty: Import media and dropping are the only actions (founder decision); no tracks to add into. */}
              {!empty && (
                <Popover
                  open={addOpen}
                  onClose={() => setAddOpen(false)}
                  label="Add track"
                  placement="below"
                  trigger={
                    <IconButton label="Add track" muted className={styles.addTrack} data-popover-trigger aria-expanded={addOpen} onClick={() => setAddOpen((o) => !o)}>
                      <Plus size={16} />
                    </IconButton>
                  }
                >
                  <div className={styles.menu}>
                    {/* dark-headers.png: the kind's icon before each row. */}
                    <button type="button" className={`${styles.menuRow} ${styles.menuRowIcon}`} onClick={() => addTrack("picture")}>
                      <Film size={16} aria-hidden />
                      Add video track
                    </button>
                    <button type="button" className={`${styles.menuRow} ${styles.menuRowIcon}`} onClick={() => addTrack("sound")}>
                      <AudioLines size={16} aria-hidden />
                      Add audio track
                    </button>
                  </div>
                </Popover>
              )}
            </div>
            <div
              className={styles.ruler}
              data-time-area
              style={{ left: TRACK_AREA_LEFT, width: scale.contentWidth }}
              onPointerDown={onRulerPointerDown}
              aria-hidden
            >
              {minorTicks.map((sec) => (
                <span key={`m${sec}`} className={styles.minor} style={{ left: timeToX(sec * fps, ppf) }} />
              ))}
              {majorTicks.map((sec) => {
                const x = timeToX(sec * fps, ppf);
                return (
                  <span key={`M${sec}`} className={styles.major} style={{ left: x }}>
                    <TickLabel x={x} ppf={ppf} end={scale.contentWidth}>
                      {formatRuler(Math.round(sec * fps), fps)}
                    </TickLabel>
                  </span>
                );
              })}
              {liveRange && (
                <span
                  className={styles.range}
                  style={{ left: timeToX(liveRange.start, ppf), width: Math.max(2, timeToX(liveRange.end - liveRange.start, ppf)) }}
                  title="Drag to the Agent to reference this range"
                  onPointerDown={(e) => {
                    e.stopPropagation();
                    if (e.button !== 0 || drag?.kind === "range") return;
                    const label = `${formatCompact(liveRange.start, fps)}–${formatCompact(liveRange.end, fps)}`;
                    beginItemDrag({ kind: "reference", target: { kind: "range", start: liveRange.start, end: liveRange.end, label } }, e);
                  }}
                />
              )}
            </div>
            {/* The playhead's head and the live readouts ride with the ruler. */}
            {!empty && (
              <Playhead ppf={ppf} scroller={scrollerRef} style={{ top: PLAYHEAD_TOP, height: RULER_HEIGHT - PLAYHEAD_TOP }} data-playhead-head>
                <span className={styles.cap} onPointerDown={onPlayheadPointerDown} aria-hidden />
              </Playhead>
            )}
            {pickDrag && (
              <span className={styles.pickReadout} style={{ left: X(Math.min(pickDrag.start, pickDrag.end)) }} role="status">
                {rangeReadout(pickDrag.start, pickDrag.end, fps)}
              </span>
            )}
            {trimClip && trimAsset && drag?.kind === "trim" && (
              <span className={styles.readout} style={{ left: X(drag.edge === "start" ? trimClip.start + drag.delta : clipEnd(trimClip) + drag.delta) }} role="status">
                {trimReadout(trimClip, drag.edge, drag.delta, trimAsset.duration, fps)}
              </span>
            )}
            {/* Drags show no hint bubbles: the ghost, the drop slot and the new-row placeholder say where a clip
                lands. Only a refused move gets a visible reason; landings are announced to screen readers. */}
            {moveText && dragged && drag?.kind === "move" && drag.plan && !drag.plan.ok && (
              <span className={styles.dropReadout} style={{ left: X(dragged.start) }} data-blocked="" role="status">
                {moveText}
              </span>
            )}
            {moveText && drag?.kind === "move" && drag.plan?.ok && (
              <span className="visually-hidden" role="status" data-landing>
                {moveText}
              </span>
            )}
            {slot && (
              <span className="visually-hidden" role="status" data-landing>
                {slot.label}
                {slot.consequence && ` ${slot.consequence}`}
              </span>
            )}
            {fileSlot && (
              <span className="visually-hidden" role="status" data-landing>
                {fileSlot.label}
              </span>
            )}
            {/* Dropped files importing: a visible status where they will land, until they're placed. */}
            {pending.map((m) => (
              <span key={m.key} className={styles.dropReadout} style={{ left: X(m.start) }} role="status" data-testid="pending-drop">
                {m.label}
              </span>
            ))}
          </div>

          {moved && (
            <span className="visually-hidden" role="status">
              {moved}
            </span>
          )}
          {reorderTrack && reorder?.gap != null && (
            <div className={styles.reorderRule} style={{ top: reorderRuleY(reorderTrack, reorder.gap) - 1, width: TRACK_AREA_LEFT + scale.contentWidth }} aria-hidden />
          )}
          {/* Tracks */}
          {empty && (
            <EmptyBed
              left={TRACK_AREA_LEFT}
              width={scale.contentWidth}
              hasMedia={project.media.length > 0}
            />
          )}
          {ccLane && <CaptionLane seq={seq} top={RULER_HEIGHT} ppf={ppf} width={scale.contentWidth} headerWidth={TRACK_AREA_LEFT} />}
          {!empty && <LayerRows rows={layerRows.over} top={layersTop} height={layerRow} gap={ROW_GAP} ppf={ppf} width={scale.contentWidth} headerWidth={TRACK_AREA_LEFT} fps={fps} view={view} />}
          {!empty && layersBelow.map((b) => <LayerRows key={b.track} rows={layerRows.below.get(b.track)!} top={b.top} height={layerRow} gap={ROW_GAP} ppf={ppf} width={scale.contentWidth} headerWidth={TRACK_AREA_LEFT} fps={fps} view={view} />)}
          {!empty && tracks.map((t, i) => {
            const h = rowHeight(t);
            const top = rowTop.get(t.id)!;
            if ((top > view.y1 || top + extent(t) < view.y0) && !pinned.has(t.id)) return null;
            const audio = isAudioTrack(t);
            // Inaudible covers muted and soloed-out tracks (mute wins over solo).
            const silent = audio && !isAudible(seq, t.id);
            const dimmed = t.hidden || silent;
            const rowClips = inView(clipsOn.get(t.id) ?? [], view, (c) => [timeToX(geom(c).start, ppf), timeToX(geom(c).start + geom(c).dur, ppf)], (c) => c.id === held || c.id === focused?.dataset.clipId);
            const slotHere = slot && slotRows.includes(t.id);
            if (isGhost(t)) {
              return (
                <div
                  key={t.id}
                  className={styles.row}
                  style={{ top, height: h }}
                  data-track-id={t.id}
                  data-kind={rowKind(t)}
                  data-ghost=""
                  data-reject={rejectTrack === t.id || undefined}
                  aria-label={`New track ${t.ref}, added on drop`}
                >
                  <div className={styles.header} style={{ height: h, width: TRACK_AREA_LEFT }}>
                    <span className={styles.ref}>{t.ref}</span>
                    <span className={styles.newTag}>New</span>
                  </div>
                  <div className={styles.lane} style={{ left: TRACK_AREA_LEFT, width: scale.contentWidth }}>
                    {slotHere && <div className={styles.slot} style={{ left: timeToX(slot.start, ppf), width: timeToX(slot.duration, ppf) }} aria-hidden />}
                    {rowClips.map((c) => (
                      <ClipView
                        key={c.id}
                        clip={c}
                        track={t}
                        asset={assets.get(c.assetId)}
                        start={geom(c).start}
                        dur={geom(c).dur}
                        ppf={ppf}
                        from={0}
                        to={Infinity}
                        fps={fps}
                        height={h}
                        selected={selected.includes(c.id)}
                        dimmed={false}
                        silent={false}
                        picking={false}
                        tool={tool}
                        referable={false}
                        on={NO_HANDLERS_REF}
                      />
                    ))}
                  </div>
                </div>
              );
            }
            return (
              <div
                key={t.id}
                className={styles.row}
                style={{ top, height: h }}
                data-track-id={t.id}
                data-kind={rowKind(t)}
                data-locked={t.locked || undefined}
                data-reject={rejectTrack === t.id || undefined}
              >
                {/* Neither the zoom nor the scroll changes it, so they don't draw it again. */}
                <Keep deps={[seq, tracks, linkUp, keyLanes, layerRows, t, i, top, h, silent, picking, trackMenu === t.id, linkHover, reorder]}>
                  {() => (
                    <div className={styles.header} style={{ height: h, width: TRACK_AREA_LEFT }} data-moving={reorder?.id === t.id || undefined}>
                      <KeyLanesToggle seq={seq} track={t} />
                      {!picking && kindRows(t).length > 1 && (
                        <button
                          type="button"
                          className={styles.grip}
                          aria-label={`Move ${trackName(t)}, ${t.ref}`}
                          aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
                          title="Drag to reorder. Alt+Up or Alt+Down moves one place."
                          data-grip={isAudioTrack(t) ? "audio" : "video"}
                          data-invalid={(reorder?.id === t.id && !reorder.valid) || undefined}
                          onKeyDown={(e) => {
                            if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
                            e.preventDefault();
                            e.stopPropagation();
                            const rows = kindRows(t);
                            const at = rows.findIndex((x) => x.id === t.id) + (e.key === "ArrowUp" ? -1 : 1);
                            // Ids follow the place (V1, A2), so focus goes to the grip now at the new place.
                            void moveTrackTo(t, at).then((ok) => ok && requestAnimationFrame(() => {
                              const now = api.getState().project!.sequence.tracks.filter((x) => isAudioTrack(x) === isAudioTrack(t))[at];
                              if (now) document.querySelector<HTMLElement>(`[data-track-id="${CSS.escape(now.id)}"] [data-grip]`)?.focus();
                            }));
                          }}
                          onPointerDown={(e) => {
                            if (e.button !== 0) return;
                            e.preventDefault();
                            e.stopPropagation();
                            e.currentTarget.setPointerCapture?.(e.pointerId);
                            const origin = e.currentTarget.closest<HTMLElement>("[data-track-id]")!.getBoundingClientRect().top - top;
                            setReorder({ id: t.id, y: e.clientY - origin, gap: null, valid: true, origin });
                          }}
                          onPointerMove={(e) => {
                            if (reorder?.id !== t.id) return;
                            const at = e.clientY - reorder.origin;
                            setReorder({ ...reorder, y: at, ...reorderGap(t, at) });
                          }}
                          onPointerUp={(e) => {
                            if (reorder?.id !== t.id) return;
                            setReorder(null);
                            // Where the pointer is let go, not where it last moved: never a stale gap.
                            const { gap } = reorderGap(t, e.clientY - reorder.origin);
                            if (gap === null) return;
                            const from = kindRows(t).findIndex((x) => x.id === t.id);
                            void moveTrackTo(t, gap > from ? gap - 1 : gap);
                          }}
                          onPointerCancel={() => setReorder(null)}
                          onLostPointerCapture={() => setReorder((r) => (r?.id === t.id ? null : r))}
                        >
                          <GripVertical size={16} aria-hidden />
                        </button>
                      )}
                      {reorder?.id === t.id && (
                        <div
                          className={styles.reorderGhost}
                          // At a valid gap the ghost sits just above the rule, as 22H2 draws it; elsewhere it follows the pointer.
                          style={{ top: (reorder.gap === null ? reorder.y - 16 : reorderRuleY(t, reorder.gap) - GHOST_ABOVE_RULE) - top }}
                          data-invalid={!reorder.valid || undefined}
                          aria-hidden
                        >
                          <RoleIcon role={t.role} />
                          <span>{ROLE_LABEL[t.role]}</span>
                          {reorder.valid ? <GripVertical size={16} /> : <Ban size={16} className={styles.reorderBan} />}
                        </div>
                      )}
                      <button
                        type="button"
                        ref={(el) => {
                          if (el) roleButtons.current.set(t.id, el);
                          else roleButtons.current.delete(t.id);
                        }}
                        className={styles.roleBox}
                        aria-label={picking ? `Pick track ${t.ref}` : `Track ${t.ref} role and colour`}
                        data-name={`${t.ref} · ${ROLE_LABEL[t.role]}`}
                        aria-haspopup={picking ? undefined : "menu"}
                        aria-expanded={picking ? undefined : trackMenu === t.id}
                        data-open={trackMenu === t.id || undefined}
                        title={
                          picking
                            ? `Pick ${t.ref}`
                            : `${t.ref}, ${ROLE_LABEL[t.role]}. Click to change the role or clip color. Drag to the Agent to reference the whole track.`
                        }
                        onPointerDown={(e) => {
                          if (e.button !== 0 || picking) return;
                          beginItemDrag({ kind: "reference", target: { kind: "track", trackId: t.id, label: t.ref } }, e);
                        }}
                        onPointerEnter={() => setLinkHover(linkKey(t.id))}
                        onPointerLeave={() => setLinkHover(null)}
                        onFocus={() => setLinkHover(linkKey(t.id))}
                        onBlur={() => setLinkHover(null)}
                        onClick={() => onRoleClick(t)}
                      >
                        <RoleIcon role={t.role} />
                      </button>
                      {linkUp.has(t.id) && (
                        <span
                          className={styles.link}
                          data-active={linkHover === t.id || undefined}
                          // Centred between the two role icons, by the real distance between the rows (lanes may be open above).
                          style={{ top: (h / 2 + rowHeight(tracks[i - 1]!) / 2 - (rowTop.get(t.id)! - rowTop.get(tracks[i - 1]!.id)!)) / 2 - 14 }}
                          aria-hidden
                        >
                          {linkHover === t.id && (
                            <svg width="12" height="16" viewBox="0 0 12 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round">
                              <path d="M3.5 6.5V4a2.5 2.5 0 0 1 5 0v2.5M3.5 9.5V12a2.5 2.5 0 0 0 5 0V9.5M6 5.5v5" />
                            </svg>
                          )}
                        </span>
                      )}
                      {/* Icon-only (decision 09): visibility or volume at x 91, lock at x 116 on every row. */}
                      {audio ? (
                        <IconButton
                          label={t.muted ? `Unmute ${t.ref}` : `Mute ${t.ref}`}
                          aria-pressed={t.muted}
                          muted
                          className={styles.trackBtn}
                          data-slot="state"
                          onClick={() => toggleTrack(t, "muted")}
                        >
                          {t.muted ? <VolumeX size={16} /> : <Volume2 size={16} />}
                          {t.soloed && <span className={styles.soloDot} title={`${t.ref} is soloed`} aria-hidden />}
                        </IconButton>
                      ) : (
                        <IconButton
                          label={t.hidden ? `Show ${t.ref}` : `Hide ${t.ref}`}
                          aria-pressed={t.hidden}
                          muted
                          className={styles.trackBtn}
                          data-slot="state"
                          onClick={() => toggleTrack(t, "hidden")}
                        >
                          {t.hidden ? <EyeOff size={16} /> : <Eye size={16} />}
                        </IconButton>
                      )}
                      <IconButton
                        label={t.locked ? `Unlock ${t.ref}` : `Lock ${t.ref}`}
                        title={t.locked ? `Unlock ${t.ref}` : `Lock ${t.ref} so edits skip it`}
                        aria-pressed={t.locked}
                        muted
                        className={styles.trackBtn}
                        data-slot="lock"
                        onClick={() => toggleTrack(t, "locked")}
                      >
                        <Lock size={15} strokeWidth={t.locked ? 2.75 : 2} />
                      </IconButton>
                      {trackMenu === t.id && !picking && (
                        <TrackMenu
                          track={t}
                          anchorRef={trackMenuAnchor}
                          onClose={closeTrackMenu}
                          onRole={(role) => setRole(t, role)}
                          onColor={(c) => setColor(t, c)}
                          onReset={() => resetTrack(t)}
                          deleteLabel={deleteTrackInfo(t).label}
                          deleteReason={deleteTrackInfo(t).reason}
                          onDelete={() => void deleteTrack(t)}
                          {...(audio ? { onSolo: () => toggleTrack(t, "soloed") } : {})}
                        />
                      )}
                    </div>
                  )}
                </Keep>
                <div
                  className={styles.lane}
                  style={{ left: TRACK_AREA_LEFT, width: scale.contentWidth }}
                  onPointerDown={(e) => {
                    if (e.target === e.currentTarget && e.button === 0 && !api.getState().picking) api.getState().selectClips([]);
                  }}
                >
                  {slotHere && (
                    <div className={styles.slot} style={{ left: timeToX(slot.start, ppf), width: timeToX(slot.duration, ppf) }} aria-hidden />
                  )}
                  {trimClip && trimAsset && drag?.kind === "trim" && (drag.clipId === trimClip.id ? t.id === trimClip.trackId : false) && (
                    <TrimGhost clip={trimClip} asset={trimAsset} edge={drag.edge} delta={drag.delta} ppf={ppf} />
                  )}
                  {rowClips.map((c) => (
                    <ClipView
                      key={c.id}
                      clip={c}
                      track={t}
                      asset={assets.get(c.assetId)}
                      start={geom(c).start}
                      dur={geom(c).dur}
                      ppf={ppf}
                      from={Math.max(0, view.x0 - timeToX(geom(c).start, ppf))}
                      to={Math.min(Math.max(timeToX(geom(c).dur, ppf), MIN_SOUND_BOX), view.x1 - timeToX(geom(c).start, ppf))}
                      fps={fps}
                      height={h}
                      selected={selected.includes(c.id)}
                      dimmed={dimmed}
                      silent={silent}
                      picking={!!picking}
                      tool={tool}
                      referable={!picking}
                      on={handlers}
                    />
                  ))}
                  <CutTransitionOverlay seq={seq} trackId={t.id} ppf={ppf} />
                </div>
                <KeyLanes seq={seq} track={t} top={h} ppf={ppf} width={scale.contentWidth} headerWidth={TRACK_AREA_LEFT} />
              </div>
            );
          })}

          {/* Pick range: accent fill, edge lines across the tracks and a readout. */}
          {pickDrag && (
            <>
              <span
                className={styles.pickFill}
                style={{ left: X(Math.min(pickDrag.start, pickDrag.end)), width: timeToX(Math.abs(pickDrag.end - pickDrag.start), ppf), bottom: 0 }}
                aria-hidden
              />
              <span className={styles.pickEdge} style={{ left: X(Math.min(pickDrag.start, pickDrag.end)) - 1, bottom: 0 }} aria-hidden />
              <span className={styles.pickEdge} style={{ left: X(Math.max(pickDrag.start, pickDrag.end)) - 1, bottom: 0 }} aria-hidden />
            </>
          )}

          {/* Snap guide, playhead and readouts */}
          {snapLine !== undefined && <span className={styles.snapLine} style={{ left: X(snapLine) - 1, top: RULER_HEIGHT - 4, bottom: 0 }} aria-hidden />}
          {trimClip && drag?.kind === "trim" && (
            <span
              className={styles.guide}
              style={{
                left: X(drag.edge === "start" ? trimClip.start + clampTrim(trimClip, "start", drag.delta, trimAsset?.duration ?? Infinity) : clipEnd(trimClip) + clampTrim(trimClip, "end", drag.delta, trimAsset?.duration ?? Infinity)) - 1,
                top: rowTop.get(trimClip.trackId) ?? 0,
                height: rowHeight(tracks.find((x) => x.id === trimClip.trackId) ?? tracks[0]!),
              }}
              aria-hidden
            />
          )}
          {/* Where OS files would land (hover) and where dropped files are importing. */}
          {fileSlot && (
            <span className={styles.dropMarker} style={{ left: X(fileSlot.start) - 1, top: fileSlot.rowId && rowTop.has(fileSlot.rowId) ? rowTop.get(fileSlot.rowId) : RULER_HEIGHT, height: fileSlot.rowId && rowTop.has(fileSlot.rowId) ? rowHeight(tracks.find((x) => x.id === fileSlot.rowId)!) : lastRowBottom - RULER_HEIGHT }} aria-hidden />
          )}
          {pending.map((m) => (
            <span key={m.key} className={styles.dropMarker} data-pending="" style={{ left: X(m.start) - 1, top: m.rowId && rowTop.has(m.rowId) ? rowTop.get(m.rowId) : RULER_HEIGHT, height: m.rowId && rowTop.has(m.rowId) ? rowHeight(tracks.find((x) => x.id === m.rowId)!) : lastRowBottom - RULER_HEIGHT }} aria-hidden />
          ))}
          {/* The shaft runs from under the ruler to the bottom of the scroll area, even when tracks end early (decision: full height). */}
          {!empty && (
            <Playhead ppf={ppf} scroller={scrollerRef} style={{ top: RULER_HEIGHT, bottom: 0 }} data-playhead-line aria-hidden />
          )}
        </div>
      </OverlayScroll>
    </div>
  );
}

/**
 * The empty timeline's one bed: Import media (no media yet) or a hint to drag some in. It sits inside the
 * timeline's drop zone, which takes Media items and OS files and places them at the start.
 */
function EmptyBed({ left, width, hasMedia }: { left: number; width: number; hasMedia: boolean }) {
  const api = useEditorApi();
  const input = useRef<HTMLInputElement>(null);
  const over = useItemDrag((d) => d.zone === "timeline" && d.verdict?.ok === true);
  // One file goes on the timeline at 0; several are imported for the Media panel (as on Home).
  const placeOne = (r: { imported: { id: Id }[] } | null) => (r?.imported.length === 1 ? api.getState().insertMedia(r.imported[0]!.id, { start: 0 }) : undefined);
  const openPicker = () => {
    if (!api.getState().nativeImport()) return input.current?.click();
    void api.getState().pickAndImport().then(placeOne);
  };
  return (
    <div className={styles.emptyBed} style={{ left, width, top: RULER_HEIGHT }} data-over={over || undefined} data-testid="timeline-empty">
      {hasMedia ? (
        <span className={styles.emptyHint}>Drag media here to start the cut</span>
      ) : (
        <>
          <Button variant="primary" className={styles.importBtn} onClick={openPicker}>
            <Plus size={16} aria-hidden />
            Import media
          </Button>
          <span className={styles.emptyHint}>or drop files here</span>
        </>
      )}
      <input
        ref={input}
        type="file"
        multiple
        accept="video/*,audio/*,image/*"
        hidden
        onChange={(e) => {
          const files = Array.from(e.currentTarget.files ?? []);
          e.currentTarget.value = "";
          if (files.length) void api.getState().importFiles(files).then(placeOne);
        }}
      />
    </div>
  );
}

function TrimGhost({ clip, asset, edge, delta, ppf }: { clip: Clip; asset: MediaAsset; edge: "start" | "end"; delta: Frames; ppf: number }) {
  const d = clampTrim(clip, edge, delta, asset.duration);
  const start = edge === "start" ? clip.start + d : clip.start;
  const sourceIn = edge === "start" ? clip.sourceIn + d : clip.sourceIn;
  const dur = edge === "start" ? clip.duration - d : clip.duration + d;
  // The part of the source left outside the clip on the edge being trimmed.
  const from = edge === "start" ? Math.max(0, start - sourceIn) : start + dur;
  const to = edge === "start" ? start : start + (asset.duration - sourceIn);
  if (to - from <= 0) return null;
  return <span className={styles.ghost} style={{ left: timeToX(from, ppf), width: timeToX(to - from, ppf) }} aria-hidden />;
}

/** Part of a big component, drawn again only when one of `deps` changes: they must name everything it shows and closes over. */
const Keep = memo(
  function Keep({ children }: { deps: readonly unknown[]; children: () => ReactNode }) {
    return children();
  },
  (a, b) => a.deps.length === b.deps.length && a.deps.every((d, i) => Object.is(d, b.deps[i])),
);

function RowSlider({ onFit }: { onFit: () => void }) {
  const api = useEditorApi();
  const scale = useEditor((s) => s.rowScale);
  return (
    <span className={styles.rowZoom}>
      <Rows3 size={14} aria-hidden />
      <input
        className={styles.zoom}
        type="range"
        min={Math.log2(ROW_SCALE.min)}
        max={Math.log2(ROW_SCALE.max)}
        step={0.05}
        value={Math.log2(scale)}
        aria-label="Row height"
        title="Row height · Alt+scroll · double-click to fit"
        aria-valuetext={`${Math.round(scale * 100)} percent`}
        onChange={(e) => api.getState().setRowScale(2 ** Number(e.target.value))}
        onDoubleClick={onFit}
      />
    </span>
  );
}

function ZoomSlider() {
  const api = useEditorApi();
  const zoom = useEditor((s) => s.zoom);
  return (
    <input
      className={styles.zoom}
      type="range"
      min={0}
      max={Math.log2(MAX_ZOOM)}
      step={0.05}
      value={zoomToSlider(zoom)}
      aria-label="Zoom"
      title="Zoom · Ctrl+scroll"
      aria-valuetext={zoom === 1 ? "Fit" : `${zoom.toFixed(1)} times`}
      onChange={(e) => api.getState().setZoom(sliderToZoom(Number(e.target.value)))}
    />
  );
}

/** What a clip does with the pointer. Held in a ref: a clip is drawn again when it changes, not when the timeline is. */
interface ClipHandlers {
  down: (e: ReactPointerEvent<HTMLElement>, clip: Clip) => void;
  trim: (e: ReactPointerEvent<HTMLElement>, clip: Clip, edge: "start" | "end") => void;
  select: (clip: Clip) => void;
  /** A finished clip volume drag (10D): one edit. */
  gain: (op: EditOp, label: string) => void;
}
const NO_HANDLERS: ClipHandlers = { down: () => {}, trim: () => {}, select: () => {}, gain: () => {} };
const NO_HANDLERS_REF = { current: NO_HANDLERS };

/** A sound clip's side padding and least width keep its box this wide, however short its time (.clip[data-audio]). */
const MIN_SOUND_BOX = 16;
/** From this width (px) a clip has room to say by name what is on it. */
const NAMED_MARKS = 210;
/** The least a sound clip's shown name takes, by name: measured once, not each time its clip comes into view. */
const shortestNames = new Map<string, number>();

const ClipView = memo(function ClipView({
  clip,
  track: t,
  asset,
  start,
  dur,
  ppf,
  from,
  to,
  fps,
  height,
  selected,
  dimmed,
  silent,
  picking,
  tool,
  referable,
  on,
}: {
  clip: Clip;
  track: Track;
  asset: MediaAsset | undefined;
  start: Frames;
  dur: Frames;
  ppf: number;
  /** The part of it in view, px from its left edge. */
  from: number;
  to: number;
  fps: number;
  height: number;
  selected: boolean;
  dimmed: boolean;
  silent: boolean;
  picking: boolean;
  /** The volume line takes drags only with the Selection tool; with the razor the click splits. */
  tool: "select" | "razor";
  /** Alt-drag references the clip in the Agent. */
  referable: boolean;
  on: RefObject<ClipHandlers>;
}) {
  const audio = isAudioTrack(t);
  const name = clip.text ? (clip.text.words ? `Title · ${clip.text.words}` : "Title") : (asset?.name ?? "Missing media");
  // 10D: a clip is its projected duration less a 2 px trailing gap.
  const width = Math.max(2, timeToX(dur, ppf) - 2);
  const edgeZone = trimZoneWidth(width);
  // Diamonds on the body are the 10D title's; a media clip's keys show only in its track's lanes (17G, 60522).
  const keyTimes = clip.text ? keyframeTimes(clip) : [];
  // Whether the sound clip's name fits is measured as rendered, re-measured when its size changes (a font swap, a rename).
  const nameRef = useRef<HTMLSpanElement>(null);
  // The least a shown name takes: its first three characters and "…" (decision 04), measured where the browser can.
  const [shortest, setShortest] = useState(() => shortestNames.get(name) ?? Math.min(3, name.length) * 6.5 + 8);
  useLayoutEffect(() => {
    const el = nameRef.current;
    if (!el) return;
    const measure = () => {
      const whole = el.scrollWidth;
      const text = el.firstChild;
      let w = whole ? (whole / Math.max(1, name.length)) * Math.min(3, name.length) + 8 : Math.min(3, name.length) * 6.5 + 8;
      if (text && typeof document.createRange === "function") {
        // The first three characters, and a "…" briefly appended so it's measured in the same font (about 10 px, not one character).
        const dots = el.appendChild(document.createTextNode("\u2026"));
        const width = (node: Node, from: number, to: number) => {
          const r = document.createRange();
          r.setStart(node, from);
          r.setEnd(node, to);
          return typeof r.getBoundingClientRect === "function" ? r.getBoundingClientRect().width : 0;
        };
        const prefix = width(text, 0, Math.min(3, name.length));
        const ellipsis = width(dots, 0, 1);
        dots.remove();
        if (prefix > 0 && ellipsis > 0) shortestNames.set(name, (w = prefix + ellipsis));
      }
      setShortest(w);
    };
    const known = shortestNames.get(name);
    if (known === undefined) measure();
    else setShortest(known);
    // Another font changes it: `document.fonts` says when one is in.
    document.fonts?.addEventListener?.("loadingdone", measure);
    return () => document.fonts?.removeEventListener?.("loadingdone", measure);
  }, [name]);
  // The box as drawn: a sound clip's side padding keeps it at least 16 px wide, however short (sfx-pop at Fit: 2.78 px
  // of time in a 16 px box). Its name and waveform go across the box, the waveform's time spread to match.
  const drawW = audio ? Math.max(width, MIN_SOUND_BOX) : width;
  // Short sound (decision 04): the name ellipsises while three characters and "…" fit; below that only the
  // waveform shows, across the clip, and the name stays in the clip's label and title.
  const lay = soundLayout(drawW, height, shortest);
  const nameHidden = audio && lay.nameHidden;
  // Track colour, or the role's automatic colour. Never changes the video.
  const style = { left: timeToX(start, ppf), width, height, "--clip-tint": colorVar(clipColor(t)) } as CSSProperties;
  const state = t.hidden ? ", hidden" : silent ? (t.muted ? ", muted" : ", not heard while another track is soloed") : "";
  const label = `${picking ? "Pick " : ""}${name}, ${t.ref}, ${formatCompact(start, fps)} to ${formatCompact(start + dur, fps)}${t.locked ? ", locked" : ""}${state}`;
  return (
    <div
      className={styles.clip}
      style={style}
      role="button"
      tabIndex={0}
      aria-pressed={selected}
      aria-label={label}
      title={nameHidden ? name : undefined}
      data-clip-id={clip.id}
      data-color={clipColor(t)}
      data-selected={selected || undefined}
      data-dim={dimmed || undefined}
      data-locked={t.locked || undefined}
      data-audio={audio || undefined}
      data-keyframed={keyTimes.length > 0 || undefined}
      data-referable={referable || undefined}
      onPointerDown={(e) => {
        if (referable && e.altKey && e.button === 0) {
          beginItemDrag({ kind: "reference", target: { kind: "clip", clipId: clip.id, label: name, trackRef: t.ref, start, end: start + dur } }, e);
        }
        on.current.down(e, clip);
      }}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          on.current.select(clip);
        }
      }}
    >
      {audio ? (
        <>
          <Waveform asset={asset} sourceIn={clip.sourceIn} from={from} to={to} width={drawW} ppf={drawW / dur} fps={fps} height={height} top={lay.waveTop} />
          {/* Hidden by visibility, not display: it keeps its real width, so the measurement above never flickers. */}
          <span ref={nameRef} className={styles.name} data-hidden={nameHidden || undefined}>
            {name}
          </span>
          {!nameHidden && <UnplayableMark asset={asset} className={styles.unplayable} />}
          <GainLine
            clipId={clip.id}
            levels={levelsOf(clip, fps, 0)}
            duration={dur / fps}
            pps={(drawW / dur) * fps}
            width={drawW}
            top={lay.waveTop}
            bottom={height - 2}
            editable={!t.locked && !picking && tool === "select"}
            onCommit={(op, label) => on.current.gain(op, label)}
            // As a body click: a clip already in the selection keeps the selection as it is.
            onSelect={() => !selected && on.current.select(clip)}
          />
        </>
      ) : (
        <>
          {!clip.text && width > 64 && <ClipThumb asset={asset} />}
          <span className={styles.name}>{name}</span>
          <UnplayableMark asset={asset} className={styles.unplayable} />
          <ClipFxBadge clip={clip} room={width > NAMED_MARKS} />
          {keyTimes.map((at) => (
            <span key={at} className={styles.keyframe} style={{ left: timeToX(at, ppf), top: "50%" }} aria-hidden />
          ))}
        </>
      )}
      {/* Trim zones on every unlocked clip: no visible handle, the resize cursor on hover (item 29). */}
      {!t.locked && !picking && edgeZone > 0 && (
        <>
          <span className={styles.handle} style={{ width: edgeZone }} data-edge="start" onPointerDown={(e) => on.current.trim(e, clip, "start")} aria-hidden />
          <span className={styles.handle} style={{ width: edgeZone }} data-edge="end" onPointerDown={(e) => on.current.trim(e, clip, "end")} aria-hidden />
        </>
      )}
    </div>
  );
});

/** Times (frames from the clip start) that hold a keyframe on any property. */
function keyframeTimes(clip: Clip): Frames[] {
  const at = new Set<Frames>();
  for (const { keys } of clip.keyframes ?? []) for (const k of keys) if (k.at >= 0 && k.at <= clip.duration) at.add(k.at);
  return [...at].sort((a, b) => a - b);
}
