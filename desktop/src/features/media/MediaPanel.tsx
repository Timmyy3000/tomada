import { createPortal } from "react-dom";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type DragEvent, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { CircleAlert, FileX2, Film, ImageOff, Import as ImportIcon, Music, PanelLeftClose, Plus, Search, Shield } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Menu, MenuItem, MenuSeparator } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { Slider } from "../../components/Slider";
import { Switch } from "../../components/Switch";
import { Tabs } from "../../components/Tabs";
import { TextField } from "../../components/TextField";
import { beginItemDrag, useDropZone } from "../../app/dnd/itemDrag";
import { formatDuration, formatRuler } from "../../domain/time";
import { sceneOf } from "../../domain/versions";
import type { Id, MediaAsset, MediaKind } from "../../domain/types";
import type { ImportResult } from "../../adapter/client";
import { selectUsedAssetIds, useEditor, useEditorApi } from "../../state/store";
import { useHeaderSlots } from "../../app/layout/headerSlots";
import { EffectsPanel } from "../effects/EffectsPanel";
import { CaptionsPanel } from "../captions/CaptionsPanel";
import { MEDIA_COLLAPSE_ID, RAIL_MEDIA_ID, setMediaCollapsed, useMediaOpen } from "./ToolRail";
import styles from "./MediaPanel.module.css";
import { posterUrl, usePoster } from "./posters";
import { barHeight, levelAt, usePeaks } from "./peaks";
import { envelopePath } from "../timeline/Waveform";
import { UnplayableMark, useCantPlay, useEngineDraws } from "./UnplayableMark";
import { OverlayScroll } from "../../components/OverlayScroll";
import { flushSync } from "react-dom";
import { useListWindow } from "./listWindow";
import { Blank, Foot, GridIcon, ListIcon, ViewIcon } from "./library";
import shared from "./library.module.css";

type TypeFilter = "all" | MediaKind;
type SortKey = "added" | "name" | "duration";

const TYPE_LABELS: Record<TypeFilter, string> = { all: "All files", video: "Video", audio: "Audio", image: "Images" };
const SORT_LABELS: Record<SortKey, string> = { added: "Newest first", name: "Name", duration: "Longest first" };
/** Picture sizes in the grid, by the slider's step. */
const SIZES = ["Small", "Medium", "Large"] as const;

const hasFiles = (dt: DataTransfer) => Array.from(dt.types).includes("Files");
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
/** How long "Imported 2 files." stays when nothing else happens. */
const NOTICE_MS = 4000;

/** In a scene: whose files. */
const WHICH = [
  { value: "scene" as const, label: "This scene" },
  { value: "film" as const, label: "Whole film" },
];

type View = "grid" | "list";
/** Panel widths (UX 341683178:3935/3357/4365): three columns from 456 px, two from 220 px, a list below. */
export const GRID_THREE_PX = 456;
export const GRID_MIN_PX = 220;
/** Narrower than it opens, the panel's name and all its buttons don't fit beside each other. */
const SLIM_PX = 264;
/** The user's preferred view, per user. Below GRID_MIN_PX the list shows without changing it. */
export const MEDIA_VIEW_KEY = "tomada.mediaView.v1";
/** The size of the grid's pictures, and whether their names always show, per user. */
export const MEDIA_SIZE_KEY = "tomada.mediaSize.v1";
export const MEDIA_NAMES_KEY = "tomada.mediaNames.v1";
const load = (key: string) => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
const save = (key: string, value: string) => {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Blocked storage: the choice still holds for this session.
  }
};
/**
 * What the panel shows at `width` px (null until measured): the preferred view, or a list when too narrow for two
 * columns. Smaller pictures take a column more, larger ones a column less.
 */
export function mediaLayout(width: number | null, preferred: View, size = 1): { view: View; columns: number; narrow: boolean; forcedList: boolean } {
  const forcedList = width !== null && width < GRID_MIN_PX;
  const narrow = width !== null && width < GRID_THREE_PX;
  const view = forcedList ? "list" : preferred;
  return { view, columns: view === "grid" ? (narrow ? 2 : 3) + 1 - size : 1, narrow, forcedList };
}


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

  /** Chosen by hand, for the scene it was chosen in. */
  const [which, setWhich] = useState<{ scene: Id; show: "scene" | "film" } | null>(null);
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [type, setType] = useState<TypeFilter>("all");
  const [sort, setSort] = useState<SortKey>("added");
  const [folderId, setFolderId] = useState<Id | null>(null);
  const [options, setOptions] = useState(false);
  const closeOptions = useCallback(() => setOptions(false), []);
  const [preferred, setPreferred] = useState<View>(() => (load(MEDIA_VIEW_KEY) === "list" ? "list" : "grid"));
  const [size, setSize] = useState(() => Math.max(0, SIZES.indexOf((load(MEDIA_SIZE_KEY) ?? "Medium") as (typeof SIZES)[number])));
  const [names, setNames] = useState(() => load(MEDIA_NAMES_KEY) === "always");
  const panelRef = useRef<HTMLDivElement>(null);
  // Unknown until measured (and 0 while collapsed): keep the last width.
  const [width, setWidth] = useState<number | null>(null);
  const hasProject = project !== null;
  // Another tool of the rail shows in Media's place; Media keeps its state underneath, not its elements.
  const captions = useEditor((s) => s.railTool === "captions");
  const elsewhere = useEditor((s) => s.railTool !== "media") && docked;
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
  const { view, columns, forcedList } = mediaLayout(width, preferred, size);
  const slim = width !== null && width < SLIM_PX;
  const toggleView = () => {
    const next = preferred === "grid" ? "list" : "grid";
    setPreferred(next);
    save(MEDIA_VIEW_KEY, next);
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
    // Nothing in the scene uses them yet: they show among all files.
    const at = api.getState().project;
    if (r?.imported.length && at && sceneOf(at.id) !== null) setWhich({ scene: at.id, show: "film" });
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
  /** How many files are held over the panel; 0 when it can't be told. */
  const [dropping, setDropping] = useState<number | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const searchButton = useRef<HTMLSpanElement>(null);

  // The panel stays mounted while collapsed so search, filters and import results survive.
  // Chromium drops a scroll offset under display: none, so keep it and put it back on reopen.
  const open = useMediaOpen();
  const listScroll = useRef(0);
  const collapse = () => {
    document.getElementById(RAIL_MEDIA_ID)?.focus();
    setMediaCollapsed(true);
  };

  // In a scene, the files it uses, or all of the film's: one with nothing in it yet begins with those.
  const scene = project ? sceneOf(project.id) : null;
  const all = project?.media;
  const inScene = scene !== null && (which?.scene === project!.id ? which.show : used.size ? "scene" : "film");
  const media = useMemo(() => (inScene === "scene" ? (all ?? []).filter((m) => used.has(m.id)) : (all ?? [])), [all, used, inScene]);
  const folders = project?.folders ?? [];
  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = media.filter(
      (m) => (folderId === null || m.folderId === folderId) && (type === "all" || m.kind === type) && (!q || m.name.toLowerCase().includes(q)),
    );
    // Files that came together carry the same time, or nearly: turned round as a whole, they keep one order.
    if (sort === "added") return list.sort((a, b) => a.addedAt - b.addedAt).reverse();
    return list.sort(sort === "name" ? (a, b) => a.name.localeCompare(b.name) : (a, b) => b.duration - a.duration);
  }, [media, folderId, type, query, sort]);
  // The foot explains the picked file, or else the first one that needs help.
  const troubled = useMemo(() => visible.find(hasProblem), [visible]);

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
      setImporting(`Importing ${plural(files.length, "file", "files")}`);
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
      setImporting(`Importing ${plural(paths.length, "file", "files")}`);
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
      setDropping(item.paths.length);
      return { ok: true };
    },
    leave: () => setDropping(null),
    drop: (item) => {
      setDropping(null);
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
    setImporting("Importing");
    void api
      .getState()
      .pickAndImport()
      .then((r) => r && report(r))
      .catch((e: unknown) => setResult({ imported: [], rejected: [{ name: "Import", reason: e instanceof Error ? e.message : String(e) }] }))
      .finally(() => setImporting(null));
  };
  const search = (on: boolean) => {
    setSearching(on);
    if (on) return;
    setQuery("");
    searchButton.current?.querySelector("button")?.focus();
  };
  const inFolder = folderId === null ? undefined : folders.find((f) => f.id === folderId)?.name;
  const heading = inFolder ?? "All media";
  const count = (of: (m: MediaAsset) => boolean) => media.filter(of).length;
  const only = [type !== "all" && TYPE_LABELS[type], inFolder].filter(Boolean).join(", ");
  const viewOptions = (
    <Popover
      open={options}
      onClose={closeOptions}
      placement="below"
      offset={-76}
      gap={3}
      label="View options"
      trigger={
        <IconButton
          label={only ? `View options, showing ${only}` : "View options"}
          className={only ? styles.filtered : undefined}
          aria-haspopup="dialog"
          aria-expanded={options}
          data-popover-trigger
          onClick={() => setOptions(!options)}
        >
          <ViewIcon />
        </IconButton>
      }
    >
      {/* Only while it is open: it counts every file, and the panel is drawn again on every scroll. */}
      {options && <div className={styles.options}>
        {view === "grid" && (
          <>
            <div className={styles.option}>
              <span className={styles.optionSize}>Size</span>
              <Slider
                label="Picture size"
                max={2}
                value={size}
                valueText={SIZES[size]!}
                onDrag={(v) => {
                  if (v === null) return;
                  setSize(v);
                  save(MEDIA_SIZE_KEY, SIZES[v]!);
                }}
              />
            </div>
            <div className={styles.option} data-last>
              <span>Names in the grid</span>
              <Switch
                label="Names in the grid"
                checked={names}
                onChange={(on) => {
                  setNames(on);
                  save(MEDIA_NAMES_KEY, on ? "always" : "hover");
                }}
              />
            </div>
            <MenuSeparator />
          </>
        )}
        <Menu label="Filter and sort">
          {slim && !forcedList && (
            <>
              <MenuItem icon={view === "grid" ? <ListIcon size={15} /> : <GridIcon size={15} />} onClick={toggleView}>
                {view === "grid" ? "Show as list" : "Show as grid"}
              </MenuItem>
              <MenuSeparator />
            </>
          )}
          <div role="group" aria-label="Type">
            {(Object.keys(TYPE_LABELS) as TypeFilter[]).map((k) => (
              <MenuItem key={k} radio checked={k === type} {...(k === "all" ? { detail: media.length } : {})} onClick={() => setType(k)}>
                {TYPE_LABELS[k]}
              </MenuItem>
            ))}
          </div>
          <MenuSeparator />
          {folders.length > 0 && (
            <>
              <div role="group" aria-label="Folder">
                <MenuItem radio checked={folderId === null} onClick={() => setFolderId(null)}>
                  All folders
                </MenuItem>
                {folders.map((f) => (
                  <MenuItem key={f.id} radio checked={f.id === folderId} detail={`${count((m) => m.folderId === f.id)}`} onClick={() => setFolderId(f.id)}>
                    {f.name}
                  </MenuItem>
                ))}
              </div>
              <MenuSeparator />
            </>
          )}
          <div role="group" aria-label="Sort">
            {(Object.keys(SORT_LABELS) as SortKey[]).map((k) => (
              <MenuItem key={k} radio checked={k === sort} onClick={() => setSort(k)}>
                {SORT_LABELS[k]}
              </MenuItem>
            ))}
          </div>
        </Menu>
      </div>}
    </Popover>
  );
  // Docked, these are in the panel's header, beside its name. An empty project has only its Import.
  const headerSlot = useHeaderSlots((s) => (docked ? s.slots.media : undefined));
  const actions = media.length > 0 && (
    <span className={shared.headIcons}>
      {!slim && (
        <span ref={searchButton} className={styles.inline}>
          <IconButton label={searching ? "Close search" : "Search media"} aria-expanded={searching} onClick={() => search(!searching)}>
            <Search size={17} aria-hidden />
          </IconButton>
        </span>
      )}
      {viewOptions}
      {!slim && (
        <IconButton label={view === "grid" ? "Show as list" : "Show as grid"} onClick={toggleView}>
          {view === "grid" ? <ListIcon /> : <GridIcon />}
        </IconButton>
      )}
      <IconButton label="Import" onClick={openPicker} disabled={importing !== null}>
        <Plus size={17} aria-hidden />
      </IconButton>
    </span>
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
    const meta = asset.kind === "image" ? "Image" : `${formatDuration(asset.duration, fps)}${asset.kind !== "audio" && !asset.hasAudio ? " · no sound" : ""}`;
    beginItemDrag(
      { kind: "asset", assetId: asset.id, label: asset.name, meta, ...(asset.kind !== "audio" && posterUrl(asset) ? { thumbnailUrl: posterUrl(asset)! } : {}) },
      e,
    );
  };

  const onPanelDragOver = (e: DragEvent<HTMLDivElement>) => {
    if (!hasFiles(e.dataTransfer)) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    setDropping(e.dataTransfer.items?.length ?? 0);
  };
  const onPanelDragLeave = (e: DragEvent<HTMLDivElement>) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDropping(null);
  };
  const onPanelDrop = (e: DragEvent<HTMLDivElement>) => {
    if (!hasFiles(e.dataTransfer)) return;
    e.preventDefault();
    e.stopPropagation();
    setDropping(null);
    void runImport(Array.from(e.dataTransfer.files));
  };

  if (!project) return null;
  const activeIdx = visible.findIndex((m) => m.id === selectedAssetId);
  const tabStop = activeIdx >= drawn.from && activeIdx < drawn.to ? activeIdx : drawn.from;

  if (elsewhere) return captions ? <CaptionsPanel /> : <EffectsPanel />;

  return (
    <div
      ref={panelRef}
      className={styles.panel}
      onDragOver={onPanelDragOver}
      onDragLeave={onPanelDragLeave}
      onDrop={onPanelDrop}
      data-dropping={dropping !== null || undefined}
      data-drop-zone="media"
    >
      {docked ? (
        headerSlot && actions && createPortal(actions, headerSlot)
      ) : (
        <div className={styles.header}>
          <h2 className={styles.title}>Media</h2>
          <div className={styles.headerActions}>
            {actions}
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

      {/* Narrow, it is always there: its button has no room. */}
      {(searching || slim) && media.length > 0 && (
        <div className={styles.search}>
          <TextField
            label="Search media"
            placeholder="Search media"
            icon={<Search size={15} />}
            autoFocus={searching}
            value={query}
            onChange={(e) => {
              setQuery(e.currentTarget.value);
              // Typed while narrow, it stays when the panel is wider: what filters the list is always in sight.
              setSearching(true);
            }}
            onClear={() => setQuery("")}
            onKeyDown={(e) => {
              if (e.key !== "Escape") return;
              e.stopPropagation();
              search(false);
            }}
          />
        </div>
      )}

      {inScene && !!all?.length && <Tabs choice label="Files" className={styles.which} value={inScene} options={WHICH} onChange={(show) => setWhich({ scene: project!.id, show })} />}
      {visible.length === 0 ? (
        <div className={styles.empty}>
          {inScene === "scene" && media.length === 0 ? (
            <Blank title="Nothing is used here yet" actions={<Button onClick={() => setWhich({ scene: project!.id, show: "film" })}>Show the whole film’s files</Button>} />
          ) : media.length === 0 ? (
            <Blank
              title="Start with your footage"
              actions={
                <Button variant="primary" onClick={openPicker} disabled={importing !== null}>
                  <Plus size={15} aria-hidden />
                  Import
                </Button>
              }
            >
              <p>Import video, sound and pictures, or drop them here.</p>
            </Blank>
          ) : query.trim() ? (
            <Blank title={`Nothing called ${query.trim()}`} actions={<Button onClick={() => setQuery("")}>Clear search</Button>}>
              <p>{only ? `Only file names are searched, in ${only}.` : "Only file names are searched."}</p>
            </Blank>
          ) : (
            <Blank title={`Nothing in ${only}`} actions={<Button onClick={() => (setType("all"), setFolderId(null))}>Show all files</Button>} />
          )}
        </div>
      ) : (
        <OverlayScroll
          wrapperClassName={styles.listWrap}
          viewportRef={drawn.attach}
          className={view === "grid" ? styles.grid : styles.list}
          style={view === "grid" ? { gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` } : undefined}
          role="listbox"
          aria-label={heading}
          data-view={view}
          data-names={names || undefined}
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

      <MediaFoot
        importing={importing}
        notice={notice?.text}
        rejected={shown?.rejected ?? []}
        onRetry={openPicker}
        onDismiss={dismiss}
        asset={media.find((m) => m.id === selectedAssetId)}
        troubled={troubled}
      />

      {dropping !== null && (
        <div className={styles.drop} aria-hidden>
          <ImportIcon size={22} />
          {dropping ? `Import ${plural(dropping, "file", "files")}` : "Drop to import"}
        </div>
      )}
    </div>
  );
}

const hasProblem = (m: MediaAsset) => m.status === "missing" || m.status === "failed" || m.status === "noPreview";
const shortStatus = (m: MediaAsset) => (m.status === "missing" ? "Moved" : m.asks ? "Not allowed" : m.status === "noPreview" ? "Outside workspace" : "Can’t be read");
const fullStatus = (m: MediaAsset) => m.statusDetail ?? (m.status === "missing" ? "Moved or renamed." : m.asks ? "It is outside the project’s folder, and you haven’t allowed it." : "Couldn’t be read.");

const FIX = {
  allow: ["Allow", "Let this project use this file"],
  copy: ["Copy into workspace", "Copy the file into the workspace folder, so it plays and exports"],
  locate: ["Locate", "Choose where the file is now"],
} as const;

/**
 * The one foot of the panel: an import that runs, how it went, or what is wrong with a file and what to do about it.
 * That is the picked file, when something is; with none picked, or a sound one, the first that needs help.
 */
function MediaFoot({
  importing,
  notice,
  rejected,
  onRetry,
  onDismiss,
  asset,
  troubled,
}: {
  importing: string | null;
  notice: string | undefined;
  rejected: ImportResult["rejected"];
  onRetry: () => void;
  onDismiss: () => void;
  /** The picked file. */
  asset: MediaAsset | undefined;
  /** The first file listed that needs help. */
  troubled: MediaAsset | undefined;
}) {
  const api = useEditorApi();
  const cant = useCantPlay(asset);
  if (importing || notice || rejected.length > 0)
    return (
      <Foot
        role="status"
        aria-live="polite"
        tall={!importing && rejected.length > 0}
        title={importing ?? notice}
        actions={
          !importing &&
          rejected.length > 0 && (
            <>
              <Button onClick={onRetry}>Retry</Button>
              <Button variant="quiet" onClick={onDismiss}>
                Dismiss
              </Button>
            </>
          )
        }
      >
        {!importing && rejected.length > 0 && (
          <ul className={styles.rejected}>
            {rejected.map((r, i) => (
              <li key={`${r.name}-${i}`}>
                <CircleAlert size={14} aria-hidden />
                <span>
                  <strong title={r.name}>{r.name}</strong> wasn’t imported. {r.reason}
                </span>
              </li>
            ))}
          </ul>
        )}
      </Foot>
    );
  const fixOf = (m: MediaAsset) => api.getState().mediaFix(m);
  const of = asset && (hasProblem(asset) || cant || fixOf(asset)) ? asset : troubled;
  if (!of) return null;
  const fix = fixOf(of);
  const bad = hasProblem(of);
  return (
    <Foot
      tall={fix === "copy"}
      data-media-detail={of.id}
      title={bad || !cant ? of.name : cant.part === "sound" ? `The sound of ${of.name} can’t be played here` : `${of.name} can’t be played here`}
      actions={
        fix && (
          <Button title={FIX[fix][1]} onClick={() => void api.getState().fixMedia(of.id)}>
            {FIX[fix][0]}
          </Button>
        )
      }
    >
      <p className="selectable">{bad ? fullStatus(of) : cant && of === asset ? `${cant.reason} ${cant.fix}` : "It plays here, but it is outside the workspace, where export can’t read it yet."}</p>
    </Foot>
  );
}

function MediaRow({
  grid,
  compact,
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
  /** Below the grid's width (UX): the extension always shows. */
  compact: boolean;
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
  const problem = hasProblem(asset);
  const cant = useCantPlay(asset);
  const detailId = `media-detail-${asset.id}`;
  const unseen = cant !== null && cant.part !== "sound";
  const meta = problem
    ? shortStatus(asset)
    : asset.status === "analyzing"
      ? asset.looking ? "Still looking…" : "Analyzing…"
      : unseen ? "Can’t play" : asset.kind === "image" ? "Image" : formatRuler(asset.duration, fps);
  return (
    <div
      role="option"
      aria-selected={selected}
      aria-posinset={index + 1}
      aria-setsize={count}
      tabIndex={tabIndex}
      data-asset-id={asset.id}
      className={grid ? styles.tile : styles.row}
      data-problem={problem || unseen || undefined}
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
      title={used ? `${asset.name}, on the timeline` : asset.name}
      aria-describedby={problem ? detailId : undefined}
    >
      <Thumb asset={asset} grid={grid} fps={fps} used={used} unseen={unseen} />
      {grid ? <span className={styles.tileName}>{asset.name}</span> : compact ? <OneLineName name={asset.name} /> : <span className={styles.name}>{asset.name}</span>}
      <span className={grid ? "visually-hidden" : styles.meta}>
        {meta}
        {!unseen && !grid && <UnplayableMark asset={asset} className={styles.unplayable} />}
        {inSource && <span className="visually-hidden">, in the viewer</span>}
      </span>
      {!unseen && grid && <UnplayableMark asset={asset} className={styles.tileMark} />}
      {used && <span className="visually-hidden">On timeline</span>}
      {problem && (
        // Only the item's description (aria-describedby reads hidden text): aria-hidden keeps it out of the item's
        // name, so a screen reader says it once.
        <span id={detailId} className="visually-hidden" aria-hidden>
          {fullStatus(asset)}
        </span>
      )}
    </div>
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
    // It calls once for every name that comes, all of them after one layout: measuring each as it is drawn made a long
    // list slower to scroll.
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    let live = true;
    // Measured before DM Sans arrived, the cut would be for the fallback font.
    if (document.fonts?.status !== "loaded") void document.fonts?.ready.then(() => live && fit());
    return () => {
      live = false;
      ro.disconnect();
    };
  }, [stem, ext]);
  return (
    <>
      <span ref={box} className={styles.oneLine} aria-hidden>
        <span className={styles.stem}>{cut ?? stem}</span>
        {ext && <span className={styles.ext}>{ext}</span>}
      </span>
      {/* What is read out: whole, and in one piece. */}
      <span className="visually-hidden">{name}</span>
    </>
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

function Thumb({ asset, grid, fps, used, unseen }: { asset: MediaAsset; grid: boolean; fps: number; used: boolean; /** This computer can't show it. */ unseen: boolean }) {
  const poster = usePoster(asset);
  const engineDraws = useEngineDraws();
  const [broken, setBroken] = useState<string | null>(null);
  // On a tile the length sits on the picture; in a row it is at the end of the line.
  const badge = grid && asset.status === "ready" && asset.kind !== "image" && <span className={styles.length}>{formatRuler(asset.duration, fps)}</span>;
  const dot = used && <span className={styles.used} />;
  const bad = hasProblem(asset) || unseen;
  if (poster.state === "audio" && !bad) {
    return (
      <span className={`${styles.thumb} ${styles.sound}`} aria-hidden>
        {grid ? <TileWave asset={asset} fps={fps} /> : <Music size={15} />}
        {badge}
        {dot}
      </span>
    );
  }
  // The engine draws it on the timeline: it has no thumbnail, and nothing is wrong with it.
  const drawn = engineDraws && asset.status === "ready";
  // A file Tomada can't reach here has no picture, whatever poster it had (UX).
  const state = bad || poster.state === "audio" || (poster.state === "ready" && broken === poster.url) ? "failed" : poster.state;
  return (
    <span className={styles.thumb} data-state={state} aria-hidden title={state === "failed" && !drawn ? "No preview" : undefined}>
      {poster.state === "ready" && state === "ready" && <img src={poster.url} alt="" draggable={false} onError={() => setBroken(poster.url)} />}
      {(state === "loading" || (state === "failed" && drawn)) && <Film size={grid ? 18 : 15} />}
      {state === "failed" && !drawn && (bad ? asset.asks ? <Shield size={grid ? 18 : 15} /> : <FileX2 size={grid ? 18 : 15} /> : <ImageOff size={grid ? 18 : 15} />)}
      {state === "failed" && !drawn && !bad && grid && <span className={styles.thumbLabel}>No preview</span>}
      {badge}
      {dot}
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
  if (!peaks) return <span ref={mark} className={styles.waveWait}><Music size={18} /></span>;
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
