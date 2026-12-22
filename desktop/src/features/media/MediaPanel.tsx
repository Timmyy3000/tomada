import { createPortal } from "react-dom";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type DragEvent, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { Check, ChevronDown, CircleAlert, Film, ImageOff, Import as ImportIcon, LayoutGrid, List, Music, PanelLeftClose, Search, SlidersHorizontal, X } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { beginItemDrag, useDropZone } from "../../app/dnd/itemDrag";
import { formatDuration, formatRuler } from "../../domain/time";
import type { Id, MediaAsset, MediaKind } from "../../domain/types";
import type { ImportResult } from "../../adapter/client";
import { selectUsedAssetIds, useEditor, useEditorApi } from "../../state/store";
import { useHeaderSlots } from "../../app/layout/headerSlots";
import { EffectsPanel } from "../effects/EffectsPanel";
import { TextPanel } from "../captions/TextPanel";
import { MEDIA_COLLAPSE_ID, RAIL_MEDIA_ID, setMediaCollapsed, useMediaOpen } from "./ToolRail";
import styles from "./MediaPanel.module.css";
import { posterUrl, usePoster } from "./posters";
import { barHeight, levelAt, usePeaks } from "./peaks";
import { envelopePath } from "../timeline/Waveform";
import { UnplayableMark, useEngineDraws } from "./UnplayableMark";
import { OverlayScroll } from "../../components/OverlayScroll";
import { flushSync } from "react-dom";
import { useListWindow } from "./listWindow";

type TypeFilter = "all" | MediaKind;
type SortKey = "added" | "name" | "duration";

const TYPE_LABELS: Record<TypeFilter, string> = { all: "All types", video: "Video", audio: "Audio", image: "Image" };
const SORT_LABELS: Record<SortKey, string> = { added: "Date added", name: "Name", duration: "Duration" };

const hasFiles = (dt: DataTransfer) => Array.from(dt.types).includes("Files");
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
/** How long "Imported 2 files." stays when nothing else happens. */
const NOTICE_MS = 4000;

type View = "grid" | "list";
/** Panel widths (UX 341683178:3935/3357/4365): three columns from 456 px, two from 220 px, a list below. */
export const GRID_THREE_PX = 456;
export const GRID_MIN_PX = 220;
/** The user's preferred view, per user. Below GRID_MIN_PX the list shows without changing it. */
export const MEDIA_VIEW_KEY = "tomada.mediaView.v1";
const loadView = (): View => {
  try {
    return localStorage.getItem(MEDIA_VIEW_KEY) === "list" ? "list" : "grid";
  } catch {
    return "grid";
  }
};
/** What the panel shows at `width` px (null until measured): the preferred view, or a list when too narrow for two columns. */
export function mediaLayout(width: number | null, preferred: View): { view: View; columns: number; narrow: boolean; forcedList: boolean } {
  const forcedList = width !== null && width < GRID_MIN_PX;
  const narrow = width !== null && width < GRID_THREE_PX;
  const view = forcedList ? "list" : preferred;
  return { view, columns: view === "grid" ? (narrow ? 2 : 3) : 1, narrow, forcedList };
}
const saveView = (v: View) => {
  try {
    localStorage.setItem(MEDIA_VIEW_KEY, v);
  } catch {
    // Blocked storage: the choice still holds for this session.
  }
};

/**
 * `docked` when a dock tab already names the panel and its stack header holds the collapse
 * control: the panel then drops its own title and collapse button.
 */
export function MediaPanel({ docked = false }: { docked?: boolean } = {}) {
  const api = useEditorApi();
  const project = useEditor((s) => s.project);
  const fps = project?.sequence.fps ?? 30;
  const selectedAssetId = useEditor((s) => s.selectedAssetId);
  const playTarget = useEditor((s) => s.playTarget);
  const sourceAssetId = useEditor((s) => s.source?.assetId ?? null);
  const used = useEditor(useShallowSet(selectUsedAssetIds));

  const [query, setQuery] = useState("");
  const [type, setType] = useState<TypeFilter>("all");
  const [sort, setSort] = useState<SortKey>("added");
  const [folderId, setFolderId] = useState<Id | null>(null);
  const [menu, setMenu] = useState<"folder" | "type" | "sort" | null>(null);
  const [preferred, setPreferred] = useState<View>(loadView);
  const panelRef = useRef<HTMLDivElement>(null);
  // Unknown until measured (and 0 while collapsed): keep the last width.
  const [width, setWidth] = useState<number | null>(null);
  const hasProject = project !== null;
  // The wand (17A) shows Effects in Media's place; Media keeps its state underneath, not its elements.
  const effects = useEditor((s) => s.railTool === "effects");
  const captions = useEditor((s) => s.railTool === "captions");
  const elsewhere = docked && (effects || captions);
  useLayoutEffect(() => {
    const el = panelRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const measure = () => {
      if (el.offsetWidth > 0) setWidth(el.offsetWidth);
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [hasProject, elsewhere]);
  const { view, columns, narrow, forcedList } = mediaLayout(width, preferred);
  const toggleView = () => {
    const next = preferred === "grid" ? "list" : "grid";
    setPreferred(next);
    saveView(next);
  };
  const [importing, setImporting] = useState<string | null>(null);
  // Rejected files matter: they stay until dismissed. Success is a brief notice.
  const [result, setResult] = useState<ImportResult | null>(null);
  const [notice, setNotice] = useState<{ text: string } | null>(null);
  // Files rejected while starting a project from Home show here until dismissed.
  const lastImport = useEditor((s) => s.lastImport);
  const shown = result ?? (lastImport && lastImport.rejected.length > 0 ? lastImport : null);
  const dismiss = () => {
    setResult(null);
    setNotice(null);
    api.setState({ lastImport: null });
  };
  const report = (r: ImportResult | null) => {
    setResult(r && r.rejected.length > 0 ? r : null);
    setNotice(r && r.imported.length > 0 ? { text: `Imported ${plural(r.imported.length, "file", "files")}.` } : null);
  };
  // The notice clears itself after 4 s, or on the next click or key press.
  useEffect(() => {
    if (!notice) return;
    const clear = () => setNotice(null);
    const timer = setTimeout(clear, NOTICE_MS);
    const arm = setTimeout(() => {
      window.addEventListener("pointerdown", clear, true);
      window.addEventListener("keydown", clear, true);
    }, 0);
    return () => {
      clearTimeout(timer);
      clearTimeout(arm);
      window.removeEventListener("pointerdown", clear, true);
      window.removeEventListener("keydown", clear, true);
    };
  }, [notice]);
  const [dropping, setDropping] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);

  // The panel stays mounted while collapsed so search, filters and import results survive.
  // Chromium drops a scroll offset under display: none, so keep it and put it back on reopen.
  const open = useMediaOpen();
  const listScroll = useRef(0);
  const collapse = () => {
    document.getElementById(RAIL_MEDIA_ID)?.focus();
    setMediaCollapsed(true);
  };

  const media = project?.media ?? [];
  const folders = project?.folders ?? [];
  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = media.filter(
      (m) => (folderId === null || m.folderId === folderId) && (type === "all" || m.kind === type) && (!q || m.name.toLowerCase().includes(q)),
    );
    const cmp: Record<SortKey, (a: MediaAsset, b: MediaAsset) => number> = {
      added: (a, b) => a.addedAt - b.addedAt,
      name: (a, b) => a.name.localeCompare(b.name),
      duration: (a, b) => a.duration - b.duration,
    };
    return [...list].sort(cmp[sort]);
  }, [media, folderId, type, query, sort]);

  // A long film has a thousand files: only those in view are drawn.
  const drawn = useListWindow(visible.length, columns, [sort, type, folderId, query].join("|"), [view, columns, width].join("|"));
  const listRef = drawn.scroller;
  useLayoutEffect(() => {
    if (open && listRef.current) listRef.current.scrollTop = listScroll.current;
  }, [open]);
  const bring = (id: Id) => {
    const i = visible.findIndex((m) => m.id === id);
    if (i >= 0) drawn.bring(i);
  };

  // Linked selection: a clip picked on the timeline highlights its source here. A pick made
  // while the panel was hidden is scrolled to on reopen (after the restored offset); an
  // unchanged selection leaves the restored offset alone.
  const scrolledTo = useRef<Id | null>(null);
  useEffect(() => {
    if (!open || !selectedAssetId || scrolledTo.current === selectedAssetId) return;
    scrolledTo.current = selectedAssetId;
    bring(selectedAssetId);
    const row = listRef.current?.querySelector<HTMLElement>(`[data-asset-id="${CSS.escape(selectedAssetId)}"]`);
    row?.scrollIntoView?.({ block: "nearest" });
  }, [selectedAssetId, open]);

  const runImport = useCallback(
    async (files: File[]) => {
      if (!files.length) return;
      dismiss();
      setImporting(`Importing ${plural(files.length, "file", "files")}…`);
      try {
        report(await api.getState().importFiles(files));
      } finally {
        setImporting(null);
      }
    },
    [api],
  );

  // Files dropped from the OS in the desktop app arrive as paths (see app/dnd).
  const runPathImport = useCallback(
    async (paths: string[]) => {
      if (!paths.length) return;
      dismiss();
      setImporting(`Importing ${plural(paths.length, "file", "files")}…`);
      try {
        report(await api.getState().importDroppedPaths(paths));
      } finally {
        setImporting(null);
      }
    },
    [api],
  );
  useDropZone("media", {
    over: (item) => {
      if (item.kind !== "files") return null;
      setDropping(true);
      return { ok: true };
    },
    leave: () => setDropping(false),
    drop: (item) => {
      setDropping(false);
      if (item.kind === "files") void runPathImport(item.paths);
    },
  });

  // The desktop app imports through the native dialog (files keep their real paths);
  // the browser build uses a file input.
  const openPicker = () => {
    if (!api.getState().nativeImport()) {
      fileInput.current?.click();
      return;
    }
    dismiss();
    setImporting("Importing…");
    void api
      .getState()
      .pickAndImport()
      .then((r) => r && report(r))
      .catch((e: unknown) => setResult({ imported: [], rejected: [{ name: "Import", reason: e instanceof Error ? e.message : String(e) }] }))
      .finally(() => setImporting(null));
  };
  // Docked, Import lives in the Media tab group's header; on its own, in the panel's header.
  const headerSlot = useHeaderSlots((s) => (docked ? s.slots.media : undefined));
  const importButton = (
    <>
      {!forcedList && (
        <IconButton label={view === "grid" ? "Show as list" : "Show as grid"} onClick={toggleView}>
          {view === "grid" ? <List size={16} aria-hidden /> : <LayoutGrid size={16} aria-hidden />}
        </IconButton>
      )}
      {/* Below the list width the words don't fit beside the toggle (UX): the icon, named "Import". */}
      {forcedList ? (
        <IconButton label="Import" onClick={openPicker} disabled={importing !== null}>
          <ImportIcon size={16} aria-hidden />
        </IconButton>
      ) : (
        <Button compact onClick={openPicker} disabled={importing !== null}>
          Import
        </Button>
      )}
    </>
  );

  const preview = (id: Id) => {
    const s = api.getState();
    s.selectAsset(id);
    s.previewSource(id);
  };

  const focusRow = (id: Id) => (flushSync(() => bring(id)), listRef.current?.querySelector<HTMLElement>(`[data-asset-id="${CSS.escape(id)}"]`)?.focus());

  const onListKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!visible.length) return;
    const idx = Math.max(0, visible.findIndex((m) => m.id === selectedAssetId));
    let next: number | null = null;
    // Up and Down stay put on the first and last row rather than move sideways.
    if (e.key === "ArrowDown") next = idx + columns < visible.length ? idx + columns : idx;
    else if (e.key === "ArrowUp") next = idx - columns >= 0 ? idx - columns : idx;
    else if (e.key === "ArrowRight" && columns > 1) next = Math.min(visible.length - 1, idx + 1);
    else if (e.key === "ArrowLeft" && columns > 1) next = Math.max(0, idx - 1);
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = visible.length - 1;
    // Space is the editor's play/pause, even here. A click previews; Enter (like a
    // double-click) adds the focused item at the playhead.
    else if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      if (e.repeat) return;
      const id = (e.target as HTMLElement).closest<HTMLElement>("[data-asset-id]")?.dataset.assetId ?? visible[idx]?.id;
      if (id) void api.getState().insertAtPlayhead(id);
      return;
    }
    if (next === null) return;
    e.preventDefault();
    const target = visible[next];
    if (!target) return;
    api.getState().selectAsset(target.id);
    focusRow(target.id);
  };

  // Media → timeline or Agent: a pointer drag (HTML5 drag and drop doesn't work in the desktop window, see app/dnd).
  const onItemPointerDown = (e: ReactPointerEvent<HTMLDivElement>, asset: MediaAsset) => {
    if (e.button !== 0) return;
    const meta = `${formatDuration(asset.duration, fps)}${asset.kind !== "audio" && !asset.hasAudio ? " · no sound" : ""}`;
    beginItemDrag(
      { kind: "asset", assetId: asset.id, label: asset.name, meta, ...(asset.kind !== "audio" && posterUrl(asset) ? { thumbnailUrl: posterUrl(asset)! } : {}) },
      e,
    );
  };

  const onPanelDragOver = (e: DragEvent<HTMLDivElement>) => {
    if (!hasFiles(e.dataTransfer)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    if (!dropping) setDropping(true);
  };
  const onPanelDragLeave = (e: DragEvent<HTMLDivElement>) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDropping(false);
  };
  const onPanelDrop = (e: DragEvent<HTMLDivElement>) => {
    if (!hasFiles(e.dataTransfer)) return;
    e.preventDefault();
    e.stopPropagation();
    setDropping(false);
    void runImport(Array.from(e.dataTransfer.files));
  };

  if (!project) return null;
  const activeIdx = visible.findIndex((m) => m.id === selectedAssetId);
  const tabStop = activeIdx >= drawn.from && activeIdx < drawn.to ? activeIdx : drawn.from;
  const heading = folderId === null ? "All media" : (folders.find((f) => f.id === folderId)?.name ?? "All media");
  const folderLabels: Record<string, string> = { all: `All media (${media.length})` };
  for (const f of folders) folderLabels[f.id] = `${f.name} (${media.filter((m) => m.folderId === f.id).length})`;
  const filterMenu = (
    <Popover
      open={menu === "type"}
      onClose={() => setMenu(null)}
      placement="below"
      label={narrow ? "Filter and sort" : "Type filter"}
      trigger={
        <button
          type="button"
          className={[styles.iconTrigger, type !== "all" && styles.filtered].filter(Boolean).join(" ")}
          aria-haspopup="dialog"
          aria-expanded={menu === "type"}
          data-popover-trigger
          onClick={() => setMenu(menu === "type" ? null : "type")}
          aria-label={`Type filter: ${TYPE_LABELS[type]}${narrow ? `, sort: ${SORT_LABELS[sort]}` : ""}`}
          title="Filter"
        >
          <SlidersHorizontal size={16} aria-hidden />
        </button>
      }
    >
      <div className={styles.menu}>
        {narrow && <div className={styles.menuHeading}>Type</div>}
        <ChoiceList value={type} labels={TYPE_LABELS} onChange={(v) => { setType(v); setMenu(null); }} />
        {narrow && (
          <>
            <div className={styles.menuHeading}>Sort by</div>
            <ChoiceList value={sort} labels={SORT_LABELS} onChange={(v) => { setSort(v); setMenu(null); }} />
          </>
        )}
      </div>
    </Popover>
  );

  if (docked && effects) return <EffectsPanel />;
  if (docked && captions) return <TextPanel />;

  return (
    <div
      ref={panelRef}
      className={[styles.panel, dropping && styles.dropping].filter(Boolean).join(" ")}
      onDragOver={onPanelDragOver}
      onDragLeave={onPanelDragLeave}
      onDrop={onPanelDrop}
      data-dropping={dropping || undefined}
      data-drop-zone="media"
    >
      {docked ? (
        headerSlot && createPortal(importButton, headerSlot)
      ) : (
        <div className={styles.header}>
          <h2 className={styles.title}>Media</h2>
          <div className={styles.headerActions}>
            {importButton}
            <IconButton id={MEDIA_COLLAPSE_ID} label="Collapse left panel" onClick={collapse}>
              <PanelLeftClose size={16} />
            </IconButton>
          </div>
        </div>
      )}
      <input
        ref={fileInput}
        type="file"
        multiple
        accept="video/*,audio/*,image/*"
        hidden
        data-testid="media-import-input"
        onChange={(e) => {
          const files = Array.from(e.currentTarget.files ?? []);
          e.currentTarget.value = "";
          void runImport(files);
        }}
      />

      {(importing || shown || notice) && (
        <div className={styles.importStatus} role="status" aria-live="polite">
          {importing}
          {!importing && notice?.text}
          {!importing && shown && shown.rejected.length > 0 && (
            <div className={styles.rejections}>
              <ul>
                {shown.rejected.map((r, i) => (
                  <li key={`${r.name}-${i}`}>
                    <CircleAlert size={14} aria-hidden className={styles.errorIcon} />
                    <span>
                      <strong title={r.name}>{r.name}</strong> wasn't imported. {r.reason}
                    </span>
                  </li>
                ))}
              </ul>
              <div className={styles.rejectActions}>
                <Button compact onClick={openPicker}>
                  Retry
                </Button>
                <Button compact variant="quiet" onClick={dismiss}>
                  Dismiss
                </Button>
              </div>
            </div>
          )}
        </div>
      )}

      <div className={styles.searchRow}>
      <div className={styles.search}>
        <Search size={16} aria-hidden className={styles.searchIcon} />
        <input
          ref={searchInput}
          type="search"
          aria-label="Search media"
          placeholder="Search media"
          value={query}
          onChange={(e) => setQuery(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && query) {
              e.stopPropagation();
              setQuery("");
            }
          }}
        />
        {query && (
          <IconButton
            label="Clear search"
            className={styles.clear}
            onClick={() => {
              setQuery("");
              searchInput.current?.focus();
            }}
          >
            <X size={16} aria-hidden />
          </IconButton>
        )}
      </div>
      {narrow && filterMenu}
      </div>

      <div className={styles.filters}>
        <ChoiceMenu
          label="Folder"
          className={styles.folderMenu}
          open={menu === "folder"}
          onOpen={() => setMenu(menu === "folder" ? null : "folder")}
          onClose={() => setMenu(null)}
          value={folderId ?? "all"}
          shown={heading}
          labels={folderLabels}
          onChange={(v) => {
            setFolderId(v === "all" ? null : v);
            setMenu(null);
          }}
        />
        {narrow ? (
          <span className={styles.count}>{plural(visible.length, "file", "files")}</span>
        ) : (
          <span className={styles.filterEnd}>
            <ChoiceMenu
              label="Sort"
              open={menu === "sort"}
              onOpen={() => setMenu(menu === "sort" ? null : "sort")}
              onClose={() => setMenu(null)}
              value={sort}
              labels={SORT_LABELS}
              onChange={(v) => {
                setSort(v);
                setMenu(null);
              }}
            />
            {filterMenu}
          </span>
        )}
      </div>

      {visible.length === 0 ? (
        <p className={styles.empty}>
          {media.length === 0 ? "No media yet. Import files or drop them here." : query ? `Nothing matches “${query.trim()}”.` : "Nothing here with these filters."}
        </p>
      ) : (
        <OverlayScroll
          wrapperClassName={styles.listWrap}
          viewportRef={drawn.attach}
          className={view === "grid" ? styles.grid : styles.list}
          style={view === "grid" ? { gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` } : undefined}
          role="listbox"
          aria-label={heading}
          data-view={view}
          onKeyDown={onListKey}
          onScroll={(e) => {
            if (open) listScroll.current = e.currentTarget.scrollTop;
          }}
        >
          {drawn.before > 0 && <div role="presentation" className={styles.spacer} style={{ height: drawn.before }} />}
          {visible.slice(drawn.from, drawn.to).map((m, i) => (
            <MediaRow
              key={m.id}
              grid={view === "grid"}
              compact={forcedList}
              fix={api.getState().mediaFix(m)}
              onFix={() => void api.getState().fixMedia(m.id)}
              asset={m}
              fps={fps}
              selected={m.id === selectedAssetId}
              inSource={playTarget === "source" && sourceAssetId === m.id}
              used={used.has(m.id)}
              index={drawn.from + i}
              count={visible.length}
              tabIndex={drawn.from + i === tabStop ? 0 : -1}
              onClick={() => preview(m.id)}
              onDoubleClick={() => void api.getState().insertAtPlayhead(m.id)}
              onPointerDown={(e) => onItemPointerDown(e, m)}
            />
          ))}
          {drawn.after > 0 && <div role="presentation" className={styles.spacer} style={{ height: drawn.after }} />}
        </OverlayScroll>
      )}

      {dropping && <div className={styles.dropHint} aria-hidden>Drop to import</div>}
    </div>
  );
}

function MediaRow({
  grid,
  compact,
  fix,
  onFix,
  asset,
  fps,
  selected,
  inSource,
  used,
  index,
  count,
  tabIndex,
  onClick,
  onDoubleClick,
  onPointerDown,
}: {
  grid: boolean;
  /** Below the grid's width (UX): one line, the extension always shown, and no used check (said in the name instead). */
  compact: boolean;
  /** What can be done about a file Tomada can't use here (store.mediaFix). */
  fix: "allow" | "copy" | "locate" | null;
  onFix: () => void;
  asset: MediaAsset;
  fps: number;
  selected: boolean;
  inSource: boolean;
  used: boolean;
  /** Its place in the whole list, which is only partly on the page. */
  index: number;
  count: number;
  tabIndex: number;
  onClick: () => void;
  onDoubleClick: () => void;
  onPointerDown: (e: ReactPointerEvent<HTMLDivElement>) => void;
}) {
  const problem = asset.status === "missing" || asset.status === "failed" || asset.status === "noPreview";
  const detail = problem ? (asset.statusDetail ?? (asset.status === "missing" ? "File is missing." : "Couldn't be read.")) : undefined;
  // The same short status in list and grid (UX); the whole of it, path and all, on hover, focus and to a screen reader.
  const short = asset.status === "missing" ? "File not found" : asset.asks ? "Not allowed" : asset.status === "noPreview" ? "Outside workspace" : undefined;
  const detailId = `media-detail-${asset.id}`;
  const item = useRef<HTMLDivElement>(null);
  const [hover, setHover] = useState(false);
  const [focused, setFocused] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const tip = short !== undefined && (hover || focused) && !dismissed;
  const closeTip = useCallback(() => setDismissed(true), []);
  const meta = problem
    ? (short ?? detail!)
    : asset.status === "analyzing"
      ? asset.looking ? "Still looking…" : "Analyzing…"
      : formatRuler(asset.duration, fps);
  return (
    <div
      role="option"
      aria-selected={selected}
      aria-posinset={index + 1}
      aria-setsize={count}
      tabIndex={tabIndex}
      data-asset-id={asset.id}
      className={[grid ? styles.tile : styles.row, problem && styles.problem].filter(Boolean).join(" ")}
      draggable={false}
      onClick={onClick}
      onDoubleClick={(e) => {
        e.preventDefault(); // no word selection
        onDoubleClick();
      }}
      // A double-click's second press must not select text.
      onMouseDown={(e) => {
        if (e.detail > 1) e.preventDefault();
      }}
      onPointerDown={problem ? undefined : onPointerDown}
      // A recovery state's floating detail carries the name too, so there is one tooltip, not two.
      title={short ? undefined : compact && used ? `${asset.name}, on the timeline` : asset.name}
      aria-describedby={short ? detailId : undefined}
      ref={item}
      onPointerEnter={short ? () => setHover(true) : undefined}
      onPointerLeave={
        short
          ? () => {
              setHover(false);
              if (!focused) setDismissed(false);
            }
          : undefined
      }
      // Keyboard focus on the item or its button shows the detail; a click's focus doesn't (decision 0040).
      onFocus={short ? () => setFocused(document.documentElement.dataset.input === "keyboard") : undefined}
      onBlur={
        short
          ? (e) => {
              if (item.current?.contains(e.relatedTarget as Node | null)) return;
              setFocused(false);
              if (!hover) setDismissed(false);
            }
          : undefined
      }
    >
      <Thumb asset={asset} duration={formatDuration(asset.duration, fps)} grid={grid} fps={fps} used={used} />
      <span className={styles.rowText}>
        {compact ? <OneLineName name={asset.name} /> : <span className={styles.rowName}>{asset.name}</span>}
        <span
          className={[styles.rowMeta, problem && styles.rowError, grid && problem && !short && styles.tileProblem].filter(Boolean).join(" ")}
          // A tile clamps an unclassified error to three lines (UX grid frame); a recovery state's short status never is.
          title={problem && !short ? detail : undefined}
        >
          {problem && <CircleAlert size={12} aria-hidden />}
          {grid && !problem ? <span className="visually-hidden">{meta}</span> : meta}
          <UnplayableMark asset={asset} className={styles.unplayable} />
          {inSource && <span className="visually-hidden">, in the viewer</span>}
        </span>
        {short && (
          // Only the item's description (aria-describedby reads hidden text): aria-hidden keeps it out of the item's
          // name, so a screen reader says it once.
          <span id={detailId} className="visually-hidden" aria-hidden>
            {detail}
          </span>
        )}
        {tip && item.current && <DetailTip anchor={item.current} name={asset.name} text={detail!} onClose={closeTip} />}
        {fix && (
          <button
            type="button"
            className={styles.fix}
            // Its own action: no preview, selection or drag from the row.
            onClick={(e) => {
              e.stopPropagation();
              onFix();
            }}
            onPointerDown={(e) => e.stopPropagation()}
            onDoubleClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => e.stopPropagation()}
            title={fix === "allow" ? "Let this project use this file" : fix === "copy" ? "Copy the file into the workspace folder, so it plays and exports" : "Choose where the file is now"}
          >
            {fix === "allow" ? "Allow" : fix === "copy" ? "Copy into workspace" : "Locate…"}
          </button>
        )}
      </span>
      {used && compact && <span className="visually-hidden">On timeline</span>}
      {used && !compact && (
        <span className={grid ? styles.usedBadge : styles.used} title="Used on the timeline">
          <Check size={14} aria-hidden />
          <span className="visually-hidden">On timeline</span>
        </span>
      )}
    </div>
  );
}

const TIP_EDGE = 8;
const TIP_GAP = 6;
/**
 * A recovery state's whole reason, path and all (UX): floats beside the item on hover and keyboard focus, at the body so
 * the panel's scroll clip can't cut it, kept inside the window. Beside the item where there's room, so the item and its
 * button stay clear; else below it, else above. Escape hides it and leaves focus where it is. Screen readers get the
 * same text from the item's description, so this copy is hidden from them.
 */
function DetailTip({ anchor, name, text, onClose }: { anchor: HTMLElement; name: string; text: string; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current!;
    const place = () => {
      const a = anchor.getBoundingClientRect();
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      const w = el.offsetWidth;
      const h = el.offsetHeight;
      let left = a.right + TIP_GAP;
      let top = a.top;
      if (left + w > vw - TIP_EDGE) {
        left = a.left;
        top = a.bottom + TIP_GAP + h <= vh - TIP_EDGE ? a.bottom + TIP_GAP : a.top - TIP_GAP - h;
      }
      el.style.left = `${Math.max(TIP_EDGE, Math.min(left, vw - TIP_EDGE - w))}px`;
      el.style.top = `${Math.max(TIP_EDGE, Math.min(top, vh - TIP_EDGE - h))}px`;
    };
    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [anchor, text]);
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      // Escape is the tooltip's only while focus is on its item; anywhere else (the search box, a view) it also
      // does what it does there.
      if (anchor.contains(document.activeElement)) e.stopPropagation();
      onClose();
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [anchor, onClose]);
  return createPortal(
    <div ref={ref} className={styles.detailTip} data-media-detail aria-hidden>
      <span className={styles.detailTipName}>{name}</span>
      {text}
    </div>,
    document.body,
  );
}

/** A name on one line that loses the end of its stem, never its extension: "interview-long-ta….mp4". */
function OneLineName({ name }: { name: string }) {
  const dot = name.lastIndexOf(".");
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const ext = dot > 0 ? name.slice(dot) : "";
  const box = useRef<HTMLSpanElement>(null);
  const [cut, setCut] = useState<string | null>(null);
  // CSS ellipsis drops whole letters and leaves their room blank before the extension ("warm-lo… .m4a", L16).
  // Measure instead, so the "…" meets the extension; CSS ellipsis stays as the fallback where text can't be measured.
  useLayoutEffect(() => {
    const el = box.current;
    const stemEl = el?.firstElementChild as HTMLElement | null;
    const ctx = textMeasure();
    if (!el || !stemEl || !ctx) return;
    const fit = () => {
      ctx.font = getComputedStyle(stemEl).font;
      const room = el.clientWidth - (ext ? (el.lastElementChild as HTMLElement).offsetWidth : 0) - 0.5;
      if (ctx.measureText(stem).width <= room) return setCut(null);
      let fits = 0;
      for (let hi = stem.length; fits < hi; ) {
        const mid = (fits + hi + 1) >> 1;
        if (ctx.measureText(`${stem.slice(0, mid)}…`).width <= room) fits = mid;
        else hi = mid - 1;
      }
      setCut(`${stem.slice(0, fits).trimEnd()}…`);
    };
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    let live = true;
    // Measured before DM Sans arrived, the cut would be for the fallback font.
    void document.fonts?.ready.then(() => live && fit());
    return () => {
      live = false;
      ro.disconnect();
    };
  }, [stem, ext]);
  return (
    <span ref={box} className={styles.oneLine}>
      {/* Shortened, the whole stem is still what's read out. */}
      <span className={styles.stem}>{cut === null ? stem : <><span aria-hidden>{cut}</span><span className="visually-hidden">{stem}</span></>}</span>
      {ext && <span className={styles.ext}>{ext}</span>}
    </span>
  );
}

let measure: CanvasRenderingContext2D | null | undefined;
/** A 2D context to measure text with; null where there's none (tests, no canvas). */
function textMeasure(): CanvasRenderingContext2D | null {
  if (measure !== undefined) return measure;
  try {
    measure = typeof navigator !== "undefined" && /jsdom/i.test(navigator.userAgent) ? null : document.createElement("canvas").getContext("2d");
  } catch {
    measure = null;
  }
  return measure;
}

function Thumb({ asset, duration, grid, fps, used }: { asset: MediaAsset; duration: string; grid: boolean; fps: number; used: boolean }) {
  const poster = usePoster(asset);
  const engineDraws = useEngineDraws();
  const [broken, setBroken] = useState<string | null>(null);
  // On a tile the duration sits on the picture; in a row it's the line under the name.
  const badge = grid && asset.status === "ready" && <span className={styles.durationBadge}>{formatRuler(asset.duration, fps)}</span>;
  const cls = [styles.thumb, grid && styles.tileThumb, grid && used && styles.withUsed];
  if (poster.state === "audio") {
    return (
      <span className={[...cls, styles.audioThumb].filter(Boolean).join(" ")} aria-hidden>
        {grid ? <TileWave asset={asset} fps={fps} /> : <Music size={16} />}
        {badge}
      </span>
    );
  }
  // A file Tomada can't reach here shows the No preview fallback, whatever poster it had (UX).
  const unreachable = asset.status === "missing" || asset.status === "noPreview";
  // The engine draws it on the timeline: it has no thumbnail, and nothing is wrong with it.
  const drawn = engineDraws && asset.status === "ready";
  const state = unreachable || (poster.state === "ready" && broken === poster.url) ? "failed" : poster.state;
  return (
    <span className={cls.filter(Boolean).join(" ")} data-state={state} aria-hidden title={state === "failed" && !drawn ? "No preview" : undefined}>
      {poster.state === "ready" && state === "ready" && <img src={poster.url} alt="" draggable={false} onError={() => setBroken(poster.url)} />}
      {state === "loading" && (
        <>
          <Film size={14} />
          {!grid && <span className={styles.thumbDuration}>{duration}</span>}
        </>
      )}
      {state === "failed" && drawn && <Film size={14} />}
      {state === "failed" && !drawn && (
        <>
          <ImageOff size={12} />
          <span className={styles.thumbLabel}>No preview</span>
        </>
      )}
      {badge}
    </span>
  );
}

const WAVE_W = 160;
const WAVE_H = 90;
const WAVE_POINTS = 40;
/**
 * An audio tile's real waveform (the timeline's envelope, whole file), or a note until its peaks are decoded.
 * Decoded only once the tile has been on screen, and after any the timeline is waiting for.
 */
function TileWave({ asset, fps }: { asset: MediaAsset; fps: number }) {
  const [seen, setSeen] = useState(() => typeof IntersectionObserver === "undefined");
  const mark = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const el = mark.current?.parentElement;
    if (seen || !el) return;
    const io = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) setSeen(true);
    });
    io.observe(el);
    return () => io.disconnect();
  }, [seen]);
  const peaks = usePeaks(seen ? asset : undefined, fps, true);
  if (!peaks) return <span ref={mark} className={styles.waveWait}><Music size={20} /></span>;
  const seconds = asset.duration / fps;
  const left = 14;
  const step = (WAVE_W - 2 * left) / (WAVE_POINTS - 1);
  const xs = Array.from({ length: WAVE_POINTS }, (_, i) => left + i * step);
  const half = xs.map((_, i) =>
    i === 0 || i === WAVE_POINTS - 1 ? 0 : (barHeight(levelAt(peaks, ((i - 0.5) / WAVE_POINTS) * seconds, ((i + 0.5) / WAVE_POINTS) * seconds)) * (WAVE_H * 0.5)) / 2,
  );
  return (
    <svg className={styles.tileWave} viewBox={`0 0 ${WAVE_W} ${WAVE_H}`} preserveAspectRatio="none" aria-hidden data-wave="real">
      <path d={envelopePath(xs, half, WAVE_H / 2)} />
    </svg>
  );
}

function ChoiceMenu<K extends string>({
  label,
  className,
  open,
  onOpen,
  onClose,
  value,
  shown,
  labels,
  onChange,
}: {
  label: string;
  className?: string | undefined;
  open: boolean;
  onOpen: () => void;
  onClose: () => void;
  value: K;
  /** What the closed menu reads, when not the chosen item's label. */
  shown?: string;
  labels: Record<K, string>;
  onChange: (v: K) => void;
}) {
  const text = shown ?? labels[value];
  return (
    <Popover
      open={open}
      onClose={onClose}
      placement="below"
      label={label}
      trigger={
        <button
          type="button"
          className={[styles.dropdown, className].filter(Boolean).join(" ")}
          aria-haspopup="dialog"
          aria-expanded={open}
          data-popover-trigger
          onClick={onOpen}
          aria-label={`${label}: ${text}`}
        >
          <span className={styles.dropdownText}>{text}</span>
          <ChevronDown size={14} aria-hidden />
        </button>
      }
    >
      <div className={styles.menu}>
        <ChoiceList value={value} labels={labels} onChange={onChange} />
      </div>
    </Popover>
  );
}

function ChoiceList<K extends string>({ value, labels, onChange }: { value: K; labels: Record<K, string>; onChange: (v: K) => void }) {
  return (
    <>
      {(Object.keys(labels) as K[]).map((k) => (
        <button key={k} type="button" className={styles.menuItem} aria-pressed={k === value} onClick={() => onChange(k)}>
          <span className={styles.checkSlot}>{k === value && <Check size={14} aria-hidden />}</span>
          {labels[k]}
        </button>
      ))}
    </>
  );
}

/** Keeps a derived Set stable across renders while its members are unchanged. */
function useShallowSet<T>(selector: (s: Parameters<typeof selectUsedAssetIds>[0]) => Set<T>) {
  const prev = useRef<Set<T> | null>(null);
  return useCallback(
    (s: Parameters<typeof selectUsedAssetIds>[0]) => {
      const next = selector(s);
      const p = prev.current;
      if (p && p.size === next.size && [...next].every((v) => p.has(v))) return p;
      prev.current = next;
      return next;
    },
    [selector],
  );
}
