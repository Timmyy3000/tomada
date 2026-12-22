import { useState } from "react";
import { AudioLines, Ellipsis, Film, FoldHorizontal, FoldVertical, Magnet, Plus, Rows3, Scissors, Trash2, ZoomIn, ZoomOut } from "lucide-react";
import { IconButton } from "../../components/Button";
import { Menu, MenuItem, MenuSeparator } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { Slider } from "../../components/Slider";
import type { Frames } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { timelineCommands, type TimelineCommand } from "./commands";
import { MAX_ROWS_PER_KIND, nextRow, rowKind, type RowKind } from "./editMath";
import { clock } from "./names";
import { MAX_ZOOM, sliderToZoom, zoomToSlider, ROW_SCALE } from "./timelineMath";
import styles from "./Timeline.module.css";

/** Whether a ripple at the playhead can run, and why not. */
export type Allowed = { ok: boolean; reason?: string };

/**
 * The time, what adds a track, the rows' height, the zoom and the menu above the tracks; the tools are in the rail.
 * Drawn inside a Keep: what it shows is in its props or read here.
 */
export function TimelineToolbar({
  splitNow,
  closeGap,
  canDelete,
  empty,
  fps,
  duration,
  fit,
  closest,
  onFitRows,
}: {
  /** What the playhead and the selection allow. */
  splitNow: { n: number; reason: string | null };
  closeGap: Allowed;
  canDelete: boolean;
  empty: boolean;
  fps: number;
  duration: Frames;
  /** At the ends of the zoom. */
  fit: boolean;
  closest: boolean;
  onFitRows: () => void;
}) {
  const api = useEditorApi();
  const snapping = useEditor((s) => s.snapping);
  const playTarget = useEditor((s) => s.playTarget);
  const [menuOpen, setMenuOpen] = useState(false);
  const run = (c: TimelineCommand) => () => {
    setMenuOpen(false);
    void timelineCommands[c]?.();
  };
  const zoomBy = (by: number) => () => api.getState().setZoom(api.getState().zoom * by);
  // Empty: Import and dropping are the only actions (founder decision); there is nothing to add into, zoom or cut.
  if (empty) {
    return (
      <div className={styles.toolbar} role="toolbar" aria-label="Timeline tools">
        <span className={styles.timecode}>{clock(0, fps)}</span>
      </div>
    );
  }
  return (
    <div className={styles.toolbar} role="toolbar" aria-label="Timeline tools">
      <span className={styles.timecode} aria-live="off">
        <PlayheadTimecode fps={fps} duration={duration} />
      </span>
      {playTarget === "source" && <span className={styles.note}>Viewer is on Source</span>}
      <span className={styles.flex} />
      <AddTrack />
      <RowHeight onFit={onFitRows} />
      <IconButton label="Fit to width" title="Fit whole cut  \" aria-keyshortcuts="\ Shift+Z" aria-pressed={fit} onClick={() => api.getState().setZoom(1)}>
        <FoldHorizontal size={17} />
      </IconButton>
      <ZoomSlider />
      <Popover
        open={menuOpen}
        onClose={() => setMenuOpen(false)}
        label="Timeline options"
        placement="above"
        align="end"
        trigger={
          <IconButton label="More timeline options" data-popover-trigger aria-expanded={menuOpen} onClick={() => setMenuOpen((o) => !o)}>
            <Ellipsis size={17} />
          </IconButton>
        }
      >
        <Menu label="Timeline options">
          <MenuItem icon={<Scissors size={16} />} keys="Ctrl+K" reason={api.getState().unsupported("split") ?? (splitNow.n === 0 ? (splitNow.reason ?? "Nothing to split.") : null)} onClick={run("split")}>
            Split at playhead
          </MenuItem>
          <MenuItem icon={<Scissors size={16} />} keys="Ctrl+Shift+K" reason={api.getState().unsupported("split")} onClick={run("splitAll")}>
            Split every track
          </MenuItem>
          <MenuSeparator />
          <MenuItem icon={<ZoomIn size={16} />} keys="=" disabled={closest} onClick={zoomBy(2)}>
            Zoom in
          </MenuItem>
          <MenuItem icon={<ZoomOut size={16} />} keys="-" disabled={fit} onClick={zoomBy(0.5)}>
            Zoom out
          </MenuItem>
          <MenuItem icon={<FoldHorizontal size={16} />} keys="\" onClick={() => (setMenuOpen(false), api.getState().setZoom(1))}>
            Fit whole cut
          </MenuItem>
          <MenuItem icon={<Magnet size={16} />} keys="S" checked={snapping} onClick={() => api.getState().toggleSnapping()}>
            Snapping
          </MenuItem>
          <MenuSeparator />
          <MenuItem icon={<Trash2 size={16} />} keys="Shift+Delete" reason={closeGap.ok ? null : closeGap.reason} onClick={run("rippleDelete")}>
            Delete, close the gap
          </MenuItem>
          <MenuItem icon={<Trash2 size={16} />} keys="Delete" danger reason={api.getState().unsupported("delete") ?? (canDelete ? null : "Nothing is selected on an unlocked track.")} onClick={run("delete")}>
            Delete selection
          </MenuItem>
        </Menu>
      </Popover>
    </div>
  );
}

/** Proportional digits in a box sized by an invisible all-zero copy ("0" is DM Sans's widest digit), so the time runs without moving the total. */
function PlayheadTimecode({ fps, duration }: { fps: number; duration: Frames }) {
  const frame = useEditor((s) => s.frame);
  const now = clock(frame, fps);
  const total = clock(duration, fps);
  // As wide as the longest time it can come to.
  return (
    <>
      <span className={styles.steady}>
        <span aria-hidden className={styles.sizer}>
          {(now.length > total.length ? now : total).replace(/\d/g, "0")}
        </span>
        <span>{now}</span>
      </span>{" "}
      <span className={styles.total}>{total}</span>
    </>
  );
}

/** How tall the rows are, in a popover of its own. */
function RowHeight({ onFit }: { onFit: () => void }) {
  const api = useEditorApi();
  const [open, setOpen] = useState(false);
  const scale = useEditor((s) => s.rowScale);
  return (
    <Popover
      open={open}
      onClose={() => setOpen(false)}
      label="Row height"
      placement="above"
      align="end"
      trigger={
        <IconButton label="Row height" title="Row height  Alt+scroll" data-popover-trigger aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          <Rows3 size={17} />
        </IconButton>
      }
    >
      <div className={styles.rowHeight}>
        <Slider
          label="Row height"
          title="Row height · Alt+scroll · double-click to fit"
          min={Math.log2(ROW_SCALE.min)}
          max={Math.log2(ROW_SCALE.max)}
          step={0.05}
          value={Math.log2(scale)}
          valueText={`${Math.round(scale * 100)} percent`}
          onDrag={(v) => v !== null && api.getState().setRowScale(2 ** v)}
          onDoubleClick={onFit}
          autoFocus
        />
        <IconButton label="Fit every row" title="Every row in view" onClick={onFit}>
          <FoldVertical size={17} />
        </IconButton>
      </div>
    </Popover>
  );
}

function ZoomSlider() {
  const api = useEditorApi();
  const zoom = useEditor((s) => s.zoom);
  return (
    <Slider
      label="Zoom"
      title="Zoom · Ctrl+scroll"
      className={styles.zoom}
      max={Math.log2(MAX_ZOOM)}
      step={0.05}
      value={zoomToSlider(zoom)}
      valueText={zoom === 1 ? "Fit" : `${zoom.toFixed(1)} times`}
      onDrag={(v) => v !== null && api.getState().setZoom(sliderToZoom(v))}
    />
  );
}

/* An empty row, one edit, one undo. */
function AddTrack() {
  const api = useEditorApi();
  const [open, setOpen] = useState(false);
  const add = (kind: RowKind) => () => {
    setOpen(false);
    const s = api.getState();
    if (!s.project) return;
    const noun = kind === "picture" ? "video" : "audio";
    if (s.project.sequence.tracks.filter((t) => rowKind(t) === kind).length >= MAX_ROWS_PER_KIND) {
      return s.notify(`${MAX_ROWS_PER_KIND} ${noun} tracks is the limit.`);
    }
    const row = nextRow(s.project.sequence.tracks, kind);
    void s.edit({ type: "addTrack", track: row.track, index: row.index }, `Added ${noun} track ${row.track.ref}`, `Add ${row.track.ref}`);
  };
  return (
    <Popover
      open={open}
      onClose={() => setOpen(false)}
      label="Add track"
      placement="above"
      align="end"
      trigger={
        <IconButton label="Add track" data-popover-trigger aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          <Plus size={17} />
        </IconButton>
      }
    >
      <Menu label="Add track">
        <MenuItem icon={<Film size={16} />} onClick={add("picture")}>
          Add video track
        </MenuItem>
        <MenuItem icon={<AudioLines size={16} />} onClick={add("sound")}>
          Add audio track
        </MenuItem>
      </Menu>
    </Popover>
  );
}
