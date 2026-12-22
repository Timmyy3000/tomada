import { useState } from "react";
import { ArrowLeftFromLine, ArrowRightFromLine, Ellipsis, MousePointer2, FoldHorizontal, Magnet, Scissors, SlidersVertical, Trash2, Rows3, ZoomIn, ZoomOut } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { formatTimecode } from "../../domain/time";
import type { Frames } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { useLayout } from "../../app/layout/store";
import type { RippleKind } from "./editMath";
import { MAX_ZOOM, sliderToZoom, zoomToSlider, ROW_SCALE } from "./timelineMath";
import styles from "./Timeline.module.css";

/**
 * Toolbar widths (px) below which the zoom slider, then the secondary actions (Mixer among them), leave the row
 * (before the Mixer button and the 0045 tools: 541 and 465 px needed; the Mixer button adds MIXER_BUTTON, the
 * Selection tool, Q, W and the divider TOOLS).
 */
const MIXER_BUTTON = 80;
const TOOLS = 121;
export const TOOLBAR_FULL = 560 + MIXER_BUTTON + TOOLS;
/** With the row height slider too: it is the first to go. */
export const TOOLBAR_ROWS = TOOLBAR_FULL + 74;
export const TOOLBAR_NO_SLIDER = 480 + MIXER_BUTTON + TOOLS;

/** Whether a ripple at the playhead can run, and why not. */
export type Allowed = { ok: boolean; reason?: string };

/** The tools, the time, the zoom and the menu above the tracks. Drawn inside a Keep: what it shows is in its props or read here. */
export function TimelineToolbar({
  tool,
  allowed,
  canDelete,
  fps,
  duration,
  compactTools,
  noSlider,
  noRowSlider,
  fit,
  closest,
  split,
  ripple,
  remove,
  onFitRows,
}: {
  tool: "select" | "razor";
  /** What the playhead allows: split, trim start, trim end, ripple delete. */
  allowed: { splitNow: { n: number; reason: string | null }; trimStart: Allowed; trimEnd: Allowed; rippleDelete: Allowed };
  canDelete: boolean;
  fps: number;
  duration: Frames;
  /** What a narrow panel leaves out. */
  compactTools: boolean;
  noSlider: boolean;
  noRowSlider: boolean;
  /** At the ends of the zoom. */
  fit: boolean;
  closest: boolean;
  split: () => unknown;
  ripple: (kind: RippleKind) => unknown;
  remove: () => unknown;
  onFitRows: () => void;
}) {
  const api = useEditorApi();
  const { splitNow, trimStart, trimEnd, rippleDelete } = allowed;
  const mixerOpen = useEditor((s) => s.mixerOpen);
  const toggleMixer = () => {
    api.getState().setMixerOpen(!mixerOpen);
    if (!mixerOpen) useLayout.getState().setCollapsed("right", false);
  };
  const snapping = useEditor((s) => s.snapping);
  const playTarget = useEditor((s) => s.playTarget);
  const [menuOpen, setMenuOpen] = useState(false);
  const menu = (f: () => unknown) => {
    setMenuOpen(false);
    void f();
  };
  return (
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
        {!noRowSlider && <RowSlider onFit={onFitRows} />}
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
  );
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

function PlayheadTimecode({ fps, duration }: { fps: number; duration: Frames }) {
  const frame = useEditor((s) => s.frame);
  return <Steady value={formatTimecode(frame, fps)} total={formatTimecode(duration, fps)} />;
}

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
