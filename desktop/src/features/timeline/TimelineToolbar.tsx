import { useState } from "react";
import { Ellipsis, FileInput, Film, FoldHorizontal, FoldVertical, MousePointerClick, Music, Plus, Rows3 } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Menu, MenuItem, MenuSeparator } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { Slider } from "../../components/Slider";
import type { Frames } from "../../domain/types";
import { keyLabel } from "../../platform";
import { useEditor, useEditorApi } from "../../state/store";
import { AgentLine } from "./AgentMarks";
import { newSceneAt } from "../../domain/scenes";
import { sceneOf } from "../../domain/versions";
import { ScenePlace } from "../scenes/ScenePlace";
import { timelineCommands, type TimelineCommand } from "./commands";
import { MAX_ROWS_PER_KIND, nextRow, rowKind, type RowKind } from "./editMath";
import { clock } from "./names";
import { MAX_ZOOM, sliderToZoom, zoomToSlider, ROW_SCALE } from "./timelineMath";
import styles from "./Timeline.module.css";

/**
 * The time, what adds a track, the rows' height, the zoom and the menu above the tracks; the tools are in the rail.
 * Drawn inside a Keep: what it shows is in its props or read here.
 */
export function TimelineToolbar({
  picking,
  empty,
  fps,
  duration,
  fit,
  closest,
  onFitRows,
}: {
  /** Something on the timeline is being picked for the Agent: the bar says what to do. */
  picking: boolean;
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
  if (picking) {
    return (
      <div className={styles.toolbar} data-pick>
        <MousePointerClick size={16} aria-hidden />
        <span className={styles.pickHint} role="status">
          Pick anything, or drag a range
        </span>
        <Button variant="quiet" title="Cancel  Esc" onClick={() => api.getState().cancelPick()}>
          Cancel
        </Button>
      </div>
    );
  }
  // Empty: Import, dropping and finished projects are the only actions, all in the bed (EmptyBed); there is nothing to add into, zoom or cut.
  if (empty) {
    return (
      <div className={styles.toolbar} role="toolbar" aria-label="Timeline tools">
        <ScenePlace />
        <span className={styles.timecode}>{clock(0, fps)}</span>
      </div>
    );
  }
  return (
    <div className={styles.toolbar} role="toolbar" aria-label="Timeline tools">
      <ScenePlace />
      <span className={styles.timecode} aria-live="off">
        <PlayheadTimecode fps={fps} duration={duration} />
      </span>
      {playTarget === "source" && <span className={styles.note}>Viewer is on Source</span>}
      <AgentLine fps={fps} />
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
        {/* The other splits, and deleting, are in the project menu's Edit. An empty icon keeps the words in line with Snapping's. */}
        <Menu label="Timeline options" className={styles.optionsMenu}>
          <MenuItem icon={<></>} keys="Ctrl+Shift+K" reason={api.getState().unsupported("split")} onClick={run("splitAll")}>
            Split every track
          </MenuItem>
          <MenuSeparator />
          <MenuItem icon={<></>} keys="=" disabled={closest} onClick={zoomBy(2)}>
            Zoom in
          </MenuItem>
          <MenuItem icon={<></>} keys="-" disabled={fit} onClick={zoomBy(0.5)}>
            Zoom out
          </MenuItem>
          <MenuItem icon={<></>} keys="\" onClick={() => (setMenuOpen(false), api.getState().setZoom(1))}>
            Fit timeline
          </MenuItem>
          <MenuSeparator />
          <MenuItem keys="S" checked={snapping} onClick={() => api.getState().toggleSnapping()}>
            Snapping
          </MenuItem>
        </Menu>
      </Popover>
    </div>
  );
}

/** Proportional digits as designed, in a box sized by an invisible all-zero copy ("0" is the widest digit): what follows never moves as the time runs. */
function PlayheadTimecode({ fps, duration }: { fps: number; duration: Frames }) {
  const frame = useEditor((s) => s.frame);
  const now = clock(frame, fps);
  const total = clock(duration, fps);
  const pair = (a: string, b: string) => (
    <>
      {a} <span className={styles.total}>{b}</span>
    </>
  );
  return (
    <span className={styles.steady}>
      <span aria-hidden className={styles.sizer}>
        {pair(...([now.length > total.length ? now : total, total].map((t) => t.replace(/\d/g, "0")) as [string, string]))}
      </span>
      <span>{pair(now, total)}</span>
    </span>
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
          title={`Row height · ${keyLabel("Alt+scroll")} · double-click to fit`}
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
      title={`Zoom · ${keyLabel("Ctrl+scroll")}`}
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
/** A new scene, and behind which one it goes: only in the film, and only with an engine that has scenes. */
function NewScene({ onDone }: { onDone: () => void }) {
  const api = useEditorApi();
  const { project, frame } = api.getState();
  if (!project || sceneOf(project.id) !== null || api.getState().unsupported("addScene")) return null;
  const { after } = newSceneAt(project.sequence, frame);
  return (
    <>
      <MenuItem icon={<Plus size={16} />} {...(after ? { detail: `after ${after}` } : {})} onClick={() => (onDone(), void api.getState().newScene())}>
        New scene
      </MenuItem>
      {!api.getState().unsupported("importScenes") && (
        <MenuItem icon={<FileInput size={16} />} {...(after ? { detail: `after ${after}` } : {})} onClick={() => (onDone(), api.setState({ sceneImport: true }))}>
          Scene from a project…
        </MenuItem>
      )}
      <MenuSeparator />
    </>
  );
}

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
      <Menu label="Add track" className={styles.addMenu}>
        {open && <NewScene onDone={() => setOpen(false)} />}
        <MenuItem icon={<Film size={16} />} onClick={add("picture")}>
          Video track
        </MenuItem>
        <MenuItem icon={<Music size={16} />} onClick={add("sound")}>
          Sound track
        </MenuItem>
      </Menu>
    </Popover>
  );
}
