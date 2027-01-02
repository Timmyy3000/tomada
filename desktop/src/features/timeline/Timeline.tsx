import { ReviewMarks } from "../review/ReviewViewer";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { isAudible, sequenceDuration, withLinked } from "../../domain/edits";
import { linkWords } from "../../domain/pairs";
import { heldBy } from "../../domain/layers";
import { scenesIn } from "../../domain/scenes";
import { lanesOf, partIn, partNamed, partsOf } from "../../domain/parts";
import { FILM_ROW, FilmRow, heardHere } from "../scenes/HearFilm";
import { closedPart } from "./partEdits";
import { PART_LANE, PartHandsContext, PartMenu, PartsRow, type PartHands } from "./PartsRow";
import partStyles from "./PartsRow.module.css";
import { usePartDrag } from "./usePartDrag";
import { ClipMenu } from "./ClipMenu";
import { SceneImportHost } from "../scenes/SceneImport";
import type { MenuPlace } from "./PlacedMenu";
import type { Clip, Frames, Id, Project, Track } from "../../domain/types";
import { useItemDrag } from "../../app/dnd/itemDrag";
import { leaveField } from "../../app/spaceKey";
import { useEditor, useEditorApi } from "../../state/store";
import { assetOf } from "../../domain/clips";
import { clampTrim, rowKind, type DragContext } from "./editMath";
import { DEFAULT_PANEL_WIDTH, MAX_ZOOM, RULER_HEIGHT, scrollForZoom, snapThresholdFrames, timelineScale, timeToX, mixerHeads, TRACK_AREA_LEFT, TRACK_AREA_RIGHT_INSET, xToTime, scrollTo, fitRows, tallRow } from "./timelineMath";
import { CORNER_INSET, OverlayScroll } from "../../components/OverlayScroll";
import { isAudioTrack } from "./trackStyle";
import styles from "./Timeline.module.css";
import { CutTransitionOverlay } from "../effects/CutTransitionOverlay";
import { CaptionLane, CC_LANE } from "./CaptionLane";
import { KeyLanes, keyLanesHeight } from "../keyframes/KeyLanes";
import { inView, useViewport } from "./viewport";
import { movedMoments } from "../../domain/moments";
import { LayerRows, usualRow, useLayerRows } from "./LayerRows";
import { FEW_SOUNDS } from "../mixer/levels";
import { MasterStrip, MixerBar, stillLoud, type Loud } from "../mixer/Mixer";
import { PICTURE_FOLD, PICTURE_FOLD_GAP, PictureFold } from "../mixer/PictureFold";
import mixerStyles from "../mixer/Mixer.module.css";
import { AgentTraces, EdgeTab } from "./AgentMarks";
import { useAgentWork, useWatchAgentWork } from "./agentWork";
import { Keep } from "./Keep";
import { EmptyBed } from "./EmptyBed";
import { ClipView, TrimGhost, MIN_SOUND_BOX, NO_HANDLERS, NO_HANDLERS_REF, type ClipHandlers } from "./ClipView";
import { TimelineToolbar } from "./TimelineToolbar";
import { Playhead, RulerBand } from "./Ruler";
import { DragReadouts, DragMarks } from "./DragReadouts";
import { PointedClip } from "./PointedClip";
import { TrackHead } from "./TrackHead";
import { isTyping, useTimelineCommands } from "./useTimelineCommands";
import { useClipDrag, type Drag } from "./useClipDrag";
import { useRulerDrag } from "./useRulerDrag";
import { useTimelineDrop } from "./useTimelineDrop";
import { useTrackReorder, ROW_GAP } from "./useTrackReorder";

/** Space under the last row. */
const CONTENT_BOTTOM = 12;
/** With the mixer open: between two rows, and the whole film's level at the foot. */
const MIXER_GAP = 6;
const MASTER_HEIGHT = 54;
/** Usual row heights: titles 30, pictures 52, sound 42. */
const usualHeight = (t: Track) => (isAudioTrack(t) ? 42 : t.role === "title" ? 30 : 52);

export function Timeline() {
  const project = useEditor((s) => s.project);
  if (!project) return null;
  return <TimelineBody project={project} />;
}

function TimelineBody({ project }: { project: Project }) {
  const api = useEditorApi();
  const selectedIds = useEditor((s) => s.selectedClipIds);
  const selectedPart = useEditor((s) => s.selectedPart);
  const openedPart = useEditor((s) => s.openedPart);
  const zoom = useEditor((s) => s.zoom);
  const tool = useEditor((s) => s.tool);
  const playing = useEditor((s) => s.playing);
  const picking = useEditor((s) => s.picking);
  // 17G: tracks whose keyframe lanes are open take their room in the row layout.
  const keyLanes = useEditor((s) => s.keyLanes);

  useWatchAgentWork();

  const rootRef = useRef<HTMLDivElement>(null);
  const scrollerRef = useRef<HTMLDivElement>(null);
  const [panelWidth, setPanelWidth] = useState(DEFAULT_PANEL_WIDTH);
  const [drag, setDrag] = useState<Drag | null>(null);
  /** The sound row whose link to the picture row above shows as a chain (either role icon hovered or focused). */
  const [linkHover, setLinkHover] = useState<Id | null>(null);
  const [trackMenu, setTrackMenu] = useState<Id | null>(null);
  const [clipMenu, setClipMenu] = useState<{ at: MenuPlace; back: HTMLElement } | null>(null);
  const closeClipMenu = useCallback(() => setClipMenu(null), []);
  const [partMenu, setPartMenu] = useState<{ path: string; at: MenuPlace; back: HTMLElement } | null>(null);
  const closePartMenu = useCallback(() => setPartMenu(null), []);
  const roleButtons = useRef(new Map<Id, HTMLButtonElement>());

  const seq = project.sequence;
  const fps = seq.fps;
  const duration = sequenceDuration(seq);
  const layerRows = useLayerRows(seq);
  const parts = partsOf(seq);
  const partLanes = useMemo(() => lanesOf(parts), [parts]);
  const selected = useMemo(() => partNamed(seq, selectedPart)?.clips.map((c) => c.id) ?? selectedIds, [seq, selectedPart, selectedIds]);
  const rowScale = useEditor((s) => s.rowScale);
  // With the mixer open and more sound tracks than fit, slim rows: every level stays in view a while longer.
  const manySounds = useEditor((s) => s.mixerOpen) && seq.tracks.filter(isAudioTrack).length > FEW_SOUNDS;
  const usual = (t: Track) => (manySounds && isAudioTrack(t) ? 30 : usualHeight(t));
  const rowHeight = (t: Track) => tallRow(usual(t), rowScale);
  // The mixer is the timeline with wider heads: each level beside its own sound, the pictures folded into one row.
  const mixer = useEditor((s) => s.mixerOpen);
  const [picturesOpen, setPicturesOpen] = useState(false);
  const pictures = seq.tracks.some((t) => !isAudioTrack(t));
  const [measured, setLoud] = useState<Loud | null>(null);
  const loud = stillLoud(measured, project.id, seq);
  const heads = mixer ? mixerHeads(panelWidth) : TRACK_AREA_LEFT;
  const headsRef = useRef(heads);
  headsRef.current = heads;
  const scale = timelineScale(panelWidth, duration, zoom, fps, heads);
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
      if (api.getState().zoom !== before) zoomPointer.current = e.clientX - el.getBoundingClientRect().left - headsRef.current;
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [api]);

  const ctx = (): DragContext => {
    const s = api.getState();
    return { seq: s.project!.sequence, media: s.project!.media, playhead: s.frame, snapping: s.snapping, threshold: snapThresholdFrames(scaleRef.current.pxPerFrame) };
  };

  const frameAtClient = (clientX: number) => {
    const lane = rootRef.current?.querySelector<HTMLElement>("[data-time-area]");
    const left = lane?.getBoundingClientRect().left ?? 0;
    return xToTime(clientX - left, scaleRef.current.pxPerFrame, maxFrame);
  };
  const real = useMemo(() => new Set(seq.tracks.map((t) => t.id)), [seq.tracks]);
  const isGhost = (t: Track) => !real.has(t.id);

  /* Edits, keys and the pointer: each in its own file */

  const { range, setRange, pickDrag, setPickDrag, onRulerPointerDown, onPlayheadPointerDown } = useRulerDrag(api, fps, frameAtClient, setDrag, ctx);
  const { onGain } = useTimelineCommands(api, rootRef, ctx, range, setRange);
  const onPart = usePartDrag(api, { ctx, scaleRef, setDrag });
  const { pickClip, onClipPointerDown, onTrimPointerDown } = useClipDrag(api, { ctx, frameAtClient, scaleRef, setDrag, onPart });
  const { slot, rejectTrack, fileSlot, pending } = useTimelineDrop(api, { fps, frameAtClient, scaleRef, isGhost });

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

  const closeTrackMenu = useCallback(() => setTrackMenu(null), []);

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
    } else if (drag?.kind === "part" && partIn(seq, c.group)?.path === drag.path) start += drag.by;
    else if (drag?.kind === "moments" && c.made?.startsOn !== undefined && drag.ids.includes(c.made.startsOn)) start = Math.max(0, start + drag.by);
    else if (drag?.kind === "trim" && (drag.clipId === c.id || drag.partners.includes(c.id))) {
      const asset = assetOf(project.media, c);
      const d = clampTrim(c, drag.edge, drag.delta, asset?.duration ?? Number.MAX_SAFE_INTEGER);
      // Made longer it grows; made shorter it stays, and what goes is drawn over it (DragMarks).
      if (drag.edge === "start" && d < 0) {
        start += d;
        dur -= d;
      } else if (drag.edge === "end" && d > 0) dur += d;
    }
    return { start, dur, trackId };
  };

  // While a drag or drop previews new rows, they are drawn as ghost rows; nothing exists until the drop.
  const preview = drag?.kind === "move" && drag.plan?.ok ? drag.plan.placement : slot?.placement;
  // The same rows are the same list, or every header would be drawn again with each move of the pointer.
  const tracks = preview && (preview.tracks.length !== seq.tracks.length || preview.tracks.some((t, i) => t !== seq.tracks[i])) ? preview.tracks : seq.tracks;
  const slotRows = slot ? Object.values(slot.placement.rows) : [];
  // 18C: captions sit in their own lane above the tracks once there are any.
  const ccLane = !!seq.captions?.cues.length && seq.clips.length > 0;
  // A picture being dropped in needs its rows to land on, and they stay until it is let go: folding them again would move
  // the rows under the pointer, and it would be over another one each time.
  const carrying = useItemDrag((s) => s.item !== null);
  const landing = useRef(false);
  landing.current = carrying && (landing.current || !!slot?.placement.rows.picture);
  const folded = mixer && !picturesOpen && !landing.current;
  const gap = mixer && !manySounds ? MIXER_GAP : ROW_GAP;
  const foldTop = RULER_HEIGHT;
  // In a scene that is heard as the film, the film's voice stays under the ruler and the rows begin below it.
  const filmRow = useEditor((s) => heardHere(s) !== null) && !mixer;
  const rowsFrom = RULER_HEIGHT + (filmRow ? FILM_ROW + ROW_GAP : 0);
  let y = rowsFrom + (mixer && pictures ? PICTURE_FOLD + PICTURE_FOLD_GAP : 0);
  const partsTop = y;
  if (!folded) y += partLanes.length * (PART_LANE + ROW_GAP);
  const ccTop = y;
  if (ccLane && !folded) y += CC_LANE + ROW_GAP;
  // Text and graphics: over every clip above the tracks, or under a video track just below its row, as they are drawn.
  const layersTop = y;
  if (!folded) y += layerRows.over.places.height;
  const layersBelow: { track: number; top: number }[] = [];
  const rowTop = new Map<Id, number>();
  // A row and its open keyframe lanes: what the next row starts below.
  const extent = (t: Track) => rowHeight(t) + keyLanesHeight(seq, t, keyLanes);
  // Under video track n are the layers put below it. One with no clips has no row: they go where it would be.
  const waiting = [...layerRows.below.keys()].sort((a, b) => b - a);
  const placeBelow = (track: number) => {
    if (folded) return;
    while (waiting.length && waiting[0]! >= track) {
      const at = waiting.shift()!;
      layersBelow.push({ track: at, top: y });
      y += layerRows.below.get(at)!.places.height;
    }
  };
  for (const t of tracks) {
    if (folded && !isAudioTrack(t)) continue;
    const number = /^V(\d+)$/.exec(t.ref);
    // Those under a higher track first, then the track, then those under it.
    if (number) placeBelow(Number(number[1]));
    else if (isAudioTrack(t)) placeBelow(-Infinity);
    rowTop.set(t.id, y);
    y += extent(t) + gap;
    if (number) placeBelow(Number(number[1]) - 1);
  }
  placeBelow(-Infinity);
  const lastRowBottom = y - gap;

  // Selected in the viewer, or what an agent changed: its row, and its bar when none of that is in view, come into view.
  const reveals = useEditor((s) => s.reveals);
  const going = useAgentWork((s) => s.going);
  const asked = useRef({ reveals: 0, going });
  useLayoutEffect(() => {
    const el = scrollerRef.current;
    const was = asked.current;
    asked.current = { reveals, going };
    const work = going !== was.going ? going?.ids : undefined;
    if ((!work && reveals === was.reveals) || !el?.clientHeight) return;
    const s = api.getState();
    const ids = s.selectedLayerIds;
    const isIt = (b: { layers: readonly { id: Id }[] }) => (work ? b.layers.some((l) => work.has(l.id)) : ids.length > 0 && b.layers.length === ids.length && b.layers.every((l) => ids.includes(l.id)));
    let found: { top: number; height: number; start: Frames; end: Frames } | undefined;
    for (const { rows, places, top } of [{ ...layerRows.over, top: layersTop }, ...layersBelow.map((b) => ({ ...layerRows.below.get(b.track)!, top: b.top }))]) {
      rows.forEach((row, i) => {
        const bar = row.bars.find(isIt);
        if (bar) found = { top: top + places.rows[i]!.top, height: places.rows[i]!.height, start: bar.start, end: bar.end };
      });
    }
    // Its picture, before the sound linked to it.
    const clip = seq.clips.filter((c) => (work ? work.has(c.id) : s.selectedClipIds.includes(c.id))).sort((a, b) => (rowTop.get(a.trackId) ?? 0) - (rowTop.get(b.trackId) ?? 0))[0];
    const track = clip && tracks.find((t) => t.id === clip.trackId);
    if (clip && track && rowTop.has(track.id)) found = { top: rowTop.get(track.id)!, height: rowHeight(track), start: clip.start, end: clip.start + clip.duration };
    const span = work ? going?.span : undefined;
    if (found) el.scrollTop = scrollTo(el.scrollTop, el.clientHeight - rowsFrom, found.top - rowsFrom, found.top - rowsFrom + found.height, ROW_GAP);
    const [from, to] = span ?? (found ? [found.start, found.end] : []);
    if (from === undefined || to === undefined) return;
    const [x0, x1, wide] = [timeToX(from, ppf), timeToX(to, ppf), el.clientWidth - heads];
    if (x1 <= el.scrollLeft || x0 >= el.scrollLeft + wide) el.scrollLeft = Math.max(0, x0 - wide / 3);
  }, [reveals, going]); // eslint-disable-line react-hooks/exhaustive-deps

  const moving = useTrackReorder(api, { tracks, isGhost, rowTop, rowHeight, extent });
  const { reorder, says, moved, reorderRuleY, reorderTrack } = moving;
  // Empty timeline (decisions 05 and 07): no rows and no playhead, one bed to import or drop into.
  // With the mixer open the tracks show even without clips: their levels are in their heads.
  const empty = duration === 0 && !preview && !(mixer && seq.tracks.length > 0);
  // A picture row directly above a sound row holding its linked sound shows a link between their role icons (10D).
  const linkedTo = useMemo(() => linkWords(seq), [seq.clips, seq.tracks]); // eslint-disable-line react-hooks/exhaustive-deps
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
  const contentHeight = lastRowBottom + CONTENT_BOTTOM + (mixer ? MASTER_HEIGHT : 0);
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
    const heights = folded ? tracks.filter(isAudioTrack).map(usual) : [...tracks.map(usual), ...[layerRows.over, ...layerRows.below.values()].flatMap((l) => l.rows.map(usualRow))];
    const now = heights.reduce((sum, h) => sum + tallRow(h, rowScale), 0);
    api.getState().setRowScale(fitRows(heights, (scrollerRef.current?.clientHeight ?? 0) - (contentHeight - now)));
  };
  fitNow.current = fitRowsToView;

  const trimClip = drag?.kind === "trim" ? seq.clips.find((c) => c.id === drag.clipId) : undefined;
  const trimAsset = trimClip ? assetOf(project.media, trimClip) : undefined;
  const liveRange = drag?.kind === "range" ? { start: Math.min(drag.start, drag.end), end: Math.max(drag.start, drag.end) } : range;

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
  /** The tracks with something selected on them. */
  const litTracks = useMemo(() => new Set(seq.clips.filter((c) => selected.includes(c.id)).map((c) => c.trackId)), [seq.clips, selected]);
  const heldClip = held && seq.clips.find((c) => c.id === held);
  const pinned = new Set([focused?.closest<HTMLElement>("[data-track-id]")?.dataset.trackId, reorder?.id, trackMenu, heldClip && heldClip.trackId, heldClip && geom(heldClip).trackId]);
  const handlers = useRef<ClipHandlers>(NO_HANDLERS);
  handlers.current = {
    down: onClipPointerDown,
    trim: onTrimPointerDown,
    select: (c) => (api.getState().picking ? pickClip(c) : api.getState().selectClips(withLinked(seq, [c.id]))),
    open: (c) => {
      const path = closedPart(seq, api.getState().openedPart, c.group);
      if (path !== null) partHands.current.open(path, () => api.getState().selectClips(withLinked(seq, [c.id])));
      else if (c.scene) void api.getState().openScene(c.scene.id, c.id);
    },
    fit: (c) => void api.getState().fitScene(c.id),
    menu: (e, c) => {
      const s = api.getState();
      const path = closedPart(seq, s.openedPart, c.group);
      if (path !== null) return partHands.current.menu(e, path);
      if (!s.selectedClipIds.includes(c.id)) s.selectClips(withLinked(seq, [c.id]));
      const r = e.currentTarget.getBoundingClientRect();
      // From the keyboard there is no pointer: the menu goes under the clip.
      setClipMenu({ at: e.button === 2 ? { x: e.clientX, y: e.clientY } : { x: Math.max(r.left, 0), y: r.bottom + 4 }, back: e.currentTarget });
    },
    gain: onGain,
  };
  const partHands = useRef<PartHands>({ down: () => {}, menu: () => {}, open: () => {} });
  partHands.current = {
    down: onPart,
    menu: (e, path) => {
      api.getState().selectPart(path);
      const r = e.currentTarget.getBoundingClientRect();
      setPartMenu({ path, at: e.button === 2 ? { x: e.clientX, y: e.clientY } : { x: Math.max(r.left, 0), y: r.bottom + 4 }, back: e.currentTarget });
    },
    open: (path, then) => {
      const s = api.getState();
      s.openPart(path);
      if (then) then();
      else s.selectPart(null);
    },
  };
  const partBy = drag?.kind === "part" ? { path: drag.path, by: drag.by } : null;
  const layersBy = drag?.kind === "moments" ? { on: drag.ids, at: drag.at, by: drag.by } : partBy;
  const opened = folded ? undefined : partNamed(seq, openedPart);
  const assets = useMemo(() => new Map(project.media.map((m) => [m.id, m])), [project.media]);
  /** The scene each clip shows, or is the sound of: the same one can be shown in several places. */
  const scenes = useMemo(() => {
    const all = scenesIn(seq);
    return new Map(all.length ? seq.clips.flatMap((c) => {
      const s = c.scene && (all.find((s) => s.clip.id === c.id) ?? all.find((s) => s.scene.id === c.scene!.id && s.clip.linkId !== undefined && s.clip.linkId === c.linkId) ?? all.find((s) => s.scene.id === c.scene!.id));
      return s ? [[c.id, s] as const] : [];
    }) : []);
  }, [seq]);

  return (
    <div ref={rootRef} className={styles.root} data-dragging={drag?.kind ?? undefined} data-picking={picking ? "" : undefined} data-tool={tool} data-film-plays={playing || undefined} onPointerDownCapture={(e) => !api.getState().picking && leaveField(e)}>
      {/* Zooming step by step changes none of this but the slider, which follows the zoom itself. */}
      <Keep deps={[!!picking, mixer, mixer && seq, loud, empty, fps, duration, fit, closest]}>
        {() => mixer && !picking ? <MixerBar seq={seq} loud={loud} setLoud={setLoud} /> : <TimelineToolbar picking={!!picking} empty={empty} fps={fps} duration={duration} fit={fit} closest={closest} onFitRows={() => fitNow.current()} />}
      </Keep>

      <OverlayScroll
        axis="both"
        viewportRef={scrollerRef}
        className={styles.scroller}
        wrapperClassName={styles.scrollWrap}
        insets={{ top: RULER_HEIGHT - CORNER_INSET, left: heads - CORNER_INSET }}
        data-testid="timeline-scroller"
        data-drop-zone="timeline"
        data-timeline-scroller
      >
        <div className={styles.content} style={{ width: heads + scale.contentWidth + TRACK_AREA_RIGHT_INSET, height: contentHeight }} data-timeline-content>
          {/* Ruler band: sticky to the top of the scroller, so only the rows scroll vertically.
              It spans the full content width, so it still scrolls sideways with the lanes. */}
          <RulerBand
            heads={heads}
            fps={fps}
            ppf={ppf}
            width={scale.contentWidth}
            view={view}
            scroller={scrollerRef}
            empty={empty}
            liveRange={liveRange}
            marking={drag?.kind === "range"}
            moments={drag?.kind === "moments" ? movedMoments(seq.moments ?? [], drag.ids, drag.at) : seq.moments}
            onRulerPointerDown={onRulerPointerDown}
            onPlayheadPointerDown={onPlayheadPointerDown}
          >
            <DragReadouts heads={heads} project={project} fps={fps} ppf={ppf} drag={drag} pickDrag={pickDrag} trimClip={trimClip} trimAsset={trimAsset} reorder={reorder && { ...reorder, says }} slot={slot} fileSlot={fileSlot} pending={pending} />
            {!empty && <ReviewMarks project={project} left={heads} x={(f) => timeToX(f, ppf)} />}
            {mixer && loud && <span className={mixerStyles.loudMark} style={{ left: heads + timeToX(loud.at, ppf), width: Math.max(4, timeToX(fps / 3, ppf)) }} aria-hidden />}
          </RulerBand>
          {filmRow && <FilmRow project={project} ppf={ppf} width={scale.contentWidth} headerWidth={heads} scroller={scrollerRef} />}

          {moved && (
            <span className="visually-hidden" role="status">
              {moved}
            </span>
          )}
          {reorderTrack && reorder?.gap != null && (
            <div className={styles.reorderRule} style={{ top: reorderRuleY(reorderTrack, reorder.gap) - 1.5, width: heads + scale.contentWidth - 14 }} aria-hidden />
          )}
          {/* Tracks */}
          {empty && (
            <EmptyBed hasMedia={project.media.length > 0} />
          )}
          {mixer && pictures && !empty && <PictureFold seq={seq} top={foldTop} ppf={ppf} width={scale.contentWidth} headerWidth={heads} view={view} open={picturesOpen} onToggle={() => setPicturesOpen((o) => !o)} />}
          {mixer && loud && (
            <span className={mixerStyles.loudAt} style={{ left: heads + timeToX(loud.at, ppf), width: Math.max(4, timeToX(fps / 3, ppf)) }} aria-hidden />
          )}
          {!folded && partLanes.map((lane, i) => <PartsRow key={i} parts={lane} top={partsTop + i * (PART_LANE + ROW_GAP)} ppf={ppf} width={scale.contentWidth} headerWidth={heads} fps={fps} by={partBy} hands={partHands} />)}
          {opened && <span className={partStyles.area} style={{ left: heads + timeToX(opened.start, ppf), width: timeToX(opened.end - opened.start, ppf), top: partsTop, height: lastRowBottom - partsTop }} aria-hidden />}
          <PartHandsContext value={partHands}>
            {ccLane && !folded && <CaptionLane seq={seq} top={ccTop} ppf={ppf} width={scale.contentWidth} headerWidth={heads} by={partBy} />}
            {!empty && !folded && <LayerRows of={layerRows.over} top={layersTop} ppf={ppf} width={scale.contentWidth} headerWidth={heads} fps={fps} view={view} by={layersBy} />}
            {!empty && layersBelow.map((b) => <LayerRows key={b.track} of={layerRows.below.get(b.track)!} top={b.top} ppf={ppf} width={scale.contentWidth} headerWidth={heads} fps={fps} view={view} by={layersBy} />)}
          </PartHandsContext>
          {!empty && tracks.map((t, i) => {
            const h = rowHeight(t);
            const top = rowTop.get(t.id);
            if (top === undefined) return null;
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
                  <div className={styles.header} style={{ height: h, width: heads }}>
                    <span className={styles.ref}>{t.ref}</span>
                    <span className={styles.newTag}>New</span>
                  </div>
                  <div className={styles.lane} style={{ left: heads, width: scale.contentWidth }}>
                    {slotHere && <div className={styles.slot} style={{ left: timeToX(slot.start, ppf), width: timeToX(slot.duration, ppf) - 2 }} aria-hidden>
                      {slot.name}
                    </div>}
                    {rowClips.map((c) => (
                      <ClipView
                        key={c.id}
                        clip={c}
                        track={t}
                        asset={assets.get(c.assetId) ?? c.made?.asset ?? c.scene?.asset}
                        scene={scenes.get(c.id)}
                        start={geom(c).start}
                        dur={geom(c).dur}
                        ppf={ppf}
                        from={0}
                        to={Infinity}
                        fps={fps}
                        height={h}
                        selected={selected.includes(c.id)}
                        dimmed={false}
                        lifted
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
                style={{ top, height: h, ...(reorder?.id === t.id ? { transform: `translateY(${reorder.by}px)` } : {}) }}
                data-moving={reorder?.id === t.id || undefined}
                data-track-id={t.id}
                data-kind={rowKind(t)}
                data-locked={t.locked || undefined}
                data-reject={rejectTrack === t.id || undefined}
              >
                {/* Neither the zoom nor the scroll changes it, so they don't draw it again. */}
                <Keep deps={[seq, tracks, linkUp, keyLanes, layerRows, t, i, top, h, heads, mixer, litTracks.has(t.id), picking, trackMenu === t.id, linkHover, reorder]}>
                  {() => (
                    <TrackHead
                      seq={seq}
                      track={t}
                      top={top}
                      height={h}
                      width={heads}
                      mixer={mixer && isAudioTrack(t)}
                      on={litTracks.has(t.id)}
                      picking={!!picking}
                      moving={moving}
                      menuOpen={trackMenu === t.id}
                      setTrackMenu={setTrackMenu}
                      onCloseMenu={closeTrackMenu}
                      roleButtons={roleButtons}
                      // Centred between the two kind icons, by the real distance between the rows (lanes may be open above).
                      linkTop={linkUp.has(t.id) && !mixer ? (h / 2 + rowHeight(tracks[i - 1]!) / 2 - (rowTop.get(t.id)! - rowTop.get(tracks[i - 1]!.id)!)) / 2 - 6.5 : null}
                      linkShown={linkHover === t.id}
                      onLinkHover={(on) => setLinkHover(on ? linkKey(t.id) : null)}
                    />
                  )}
                </Keep>
                <div
                  className={styles.lane}
                  data-dim={dimmed || undefined}
                  style={{ left: heads, width: scale.contentWidth }}
                  onPointerDown={(e) => {
                    if (e.target === e.currentTarget && e.button === 0 && !api.getState().picking) api.getState().selectClips([]);
                  }}
                >
                  {slotHere && (
                    <div className={styles.slot} style={{ left: timeToX(slot.start, ppf), width: timeToX(slot.duration, ppf) - 2 }} aria-hidden>
                      {slot.name}
                    </div>
                  )}
                  {trimClip && trimAsset && drag?.kind === "trim" && (drag.clipId === trimClip.id ? t.id === trimClip.trackId : false) && (
                    <TrimGhost clip={trimClip} asset={trimAsset} edge={drag.edge} delta={drag.delta} ppf={ppf} />
                  )}
                  {rowClips.map((c) => (
                    <ClipView
                      key={c.id}
                      clip={c}
                      track={t}
                      asset={assets.get(c.assetId) ?? c.made?.asset ?? c.scene?.asset}
                      scene={scenes.get(c.id)}
                      start={geom(c).start}
                      dur={geom(c).dur}
                      ppf={ppf}
                      from={Math.max(0, view.x0 - timeToX(geom(c).start, ppf))}
                      to={Math.min(Math.max(timeToX(geom(c).dur, ppf), MIN_SOUND_BOX), view.x1 - timeToX(geom(c).start, ppf))}
                      fps={fps}
                      height={h}
                      selected={selected.includes(c.id)}
                      part={partIn(seq, c.group)?.path}
                      closed={closedPart(seq, openedPart, c.group) !== null}
                      dimmed={dimmed}
                      away={heldBy(seq.layerGroups, c.group, "hidden") || (openedPart !== null && partIn(seq, c.group)?.path !== openedPart)}
                      lifted={(drag?.kind === "move" && !!drag.plan && drag.ids.includes(c.id)) || (partBy !== null && partIn(seq, c.group)?.path === partBy.path)}
                      linked={linkedTo.get(c.id)}
                      silent={silent}
                      picking={!!picking}
                      tool={tool}
                      referable={!picking}
                      on={handlers}
                    />
                  ))}
                  <CutTransitionOverlay seq={seq} trackId={t.id} ppf={ppf} on={handlers} />
                </div>
                <KeyLanes seq={seq} track={t} top={h} ppf={ppf} width={scale.contentWidth} headerWidth={heads} />
              </div>
            );
          })}

          <AgentTraces heads={heads} ppf={ppf} />
          <DragMarks heads={heads} clips={seq.clips} ppf={ppf} drag={drag} pickDrag={pickDrag} trimClip={trimClip} trimAsset={trimAsset} fileSlot={fileSlot} pending={pending} tracks={tracks} rowTop={rowTop} rowHeight={rowHeight} lastRowBottom={lastRowBottom} />
          {/* The shaft runs from under the ruler to the bottom of the scroll area, even when tracks end early (decision: full height). */}
          {!empty && (
            <Playhead heads={heads} ppf={ppf} scroller={scrollerRef} style={{ top: RULER_HEIGHT, bottom: 8 }} data-playhead-line aria-hidden />
          )}
        </div>
      </OverlayScroll>
      {!empty && <EdgeTab scroller={scrollerRef} heads={heads} ppf={ppf} fps={fps} />}
      {mixer && !empty && <MasterStrip seq={seq} width={heads} loud={loud} setLoud={setLoud} />}
      {partMenu && !picking && <PartMenu path={partMenu.path} at={partMenu.at} back={partMenu.back} hands={partHands} onClose={closePartMenu} />}
      <SceneImportHost />
      {clipMenu && !picking && <ClipMenu at={clipMenu.at} back={clipMenu.back} onClose={closeClipMenu} />}
      {(picking || tool === "razor") && <PointedClip mode={picking ? "pick" : "razor"} frameAt={frameAtClient} />}
    </div>
  );
}
