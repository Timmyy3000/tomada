import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type DragEvent, type KeyboardEvent } from "react";
import { Check, ChevronDown, CircleAlert, Folder, Music, PanelLeftClose, Search, X } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { DND_ASSET, type AssetDragPayload } from "../../domain/dnd";
import { formatDuration } from "../../domain/time";
import type { Id, MediaAsset, MediaKind } from "../../domain/types";
import type { ImportResult } from "../../adapter/client";
import { selectUsedAssetIds, useEditor, useEditorApi } from "../../state/store";
import { MEDIA_COLLAPSE_ID, RAIL_MEDIA_ID, setMediaCollapsed, useMediaOpen } from "./ToolRail";
import { ImportTiles } from "./ImportTiles";
import { ROW_PITCH, useRowWindow } from "./useRowWindow";
import styles from "./MediaPanel.module.css";

type TypeFilter = "all" | MediaKind;
type SortKey = "added" | "name" | "duration";

const TYPE_LABELS: Record<TypeFilter, string> = { all: "All types", video: "Video", audio: "Audio", image: "Image" };
const SORT_LABELS: Record<SortKey, string> = { added: "Date added", name: "Name", duration: "Duration" };

const hasFiles = (dt: DataTransfer) => Array.from(dt.types).includes("Files") && !Array.from(dt.types).includes(DND_ASSET);
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export function MediaPanel() {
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
  const [menu, setMenu] = useState<"type" | "sort" | null>(null);
  const [importing, setImporting] = useState<string | null>(null);
  const [result, setResult] = useState<ImportResult | null>(null);
  // Files rejected while starting a project from Home show here until dismissed.
  const lastImport = useEditor((s) => s.lastImport);
  const shown = result ?? (lastImport && lastImport.rejected.length > 0 ? lastImport : null);
  const dismiss = () => {
    setResult(null);
    api.setState({ lastImport: null });
  };
  const [dropping, setDropping] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  // The panel stays mounted while collapsed so search, filters and import results survive.
  // Chromium drops a scroll offset under display: none, so keep it and put it back on reopen.
  const open = useMediaOpen();
  const listScroll = useRef(0);
  useLayoutEffect(() => {
    if (open && listRef.current) listRef.current.scrollTop = listScroll.current;
  }, [open]);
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

  // Only rows near the viewport are drawn (decision 0043: virtualise long lists).
  const rows = useRowWindow(listRef, visible.length);
  /** A row to focus once it's drawn (keyboard moves can land outside the drawn window). */
  const pendingFocus = useRef<Id | null>(null);
  useLayoutEffect(() => {
    const id = pendingFocus.current;
    if (!id) return;
    const el = listRef.current?.querySelector<HTMLElement>(`[data-asset-id="${CSS.escape(id)}"]`);
    if (el) {
      pendingFocus.current = null;
      el.focus();
    }
  });

  // Linked selection: a clip picked on the timeline highlights its source here. A pick made
  // while the panel was hidden is scrolled to on reopen (after the restored offset); an
  // unchanged selection leaves the restored offset alone.
  const scrolledTo = useRef<Id | null>(null);
  useEffect(() => {
    if (!open || !selectedAssetId || scrolledTo.current === selectedAssetId) return;
    scrolledTo.current = selectedAssetId;
    // The selected row is always drawn (it's the tab stop), at its real offset, so the browser can scroll to it.
    const row = listRef.current?.querySelector<HTMLElement>(`[data-asset-id="${CSS.escape(selectedAssetId)}"]`);
    row?.scrollIntoView?.({ block: "nearest" });
  }, [selectedAssetId, open]);

  const hasTiles = useEditor((s) => (s.importTiles ?? []).some((t) => t.projectId === s.project?.id));

  const runImport = useCallback(
    async (files: File[]) => {
      if (!files.length) return;
      dismiss();
      // Background import: a tile per file now, the work behind it.
      if (api.getState().enqueueFiles(files).length > 0) return;
      setImporting(`Importing ${plural(files.length, "file", "files")}…`);
      try {
        setResult(await api.getState().importFiles(files));
      } finally {
        setImporting(null);
      }
    },
    [api],
  );

  // The desktop app imports through the native dialog (files keep their real paths);
  // the browser build uses a file input.
  const openPicker = () => {
    if (!api.getState().nativeImport()) {
      fileInput.current?.click();
      return;
    }
    dismiss();
    if (api.getState().client.pickImportPaths) {
      void api
        .getState()
        .pickAndEnqueue()
        .catch((e: unknown) => setResult({ imported: [], rejected: [{ name: "Import", reason: e instanceof Error ? e.message : String(e) }] }));
      return;
    }
    setImporting("Importing…");
    void api
      .getState()
      .pickAndImport()
      .then((r) => r && setResult(r))
      .catch((e: unknown) => setResult({ imported: [], rejected: [{ name: "Import", reason: e instanceof Error ? e.message : String(e) }] }))
      .finally(() => setImporting(null));
  };

  const preview = (id: Id) => {
    const s = api.getState();
    s.selectAsset(id);
    s.previewSource(id);
  };


  const onListKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!visible.length) return;
    const idx = Math.max(0, visible.findIndex((m) => m.id === selectedAssetId));
    let next: number | null = null;
    if (e.key === "ArrowDown") next = Math.min(visible.length - 1, idx + 1);
    else if (e.key === "ArrowUp") next = Math.max(0, idx - 1);
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = visible.length - 1;
    // Space is the editor's play/pause, even here; Enter (or a click) previews.
    else if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      const target = visible[idx];
      if (target) preview(target.id);
      return;
    }
    if (next === null) return;
    e.preventDefault();
    const target = visible[next];
    if (!target) return;
    api.getState().selectAsset(target.id);
    rows.scrollToRow(next);
    pendingFocus.current = target.id;
  };

  const onDragStart = (e: DragEvent<HTMLDivElement>, asset: MediaAsset) => {
    const payload: AssetDragPayload = { assetId: asset.id };
    e.dataTransfer.setData(DND_ASSET, JSON.stringify(payload));
    e.dataTransfer.setData("text/plain", asset.name);
    e.dataTransfer.effectAllowed = "copy";
    setDragImage(e.dataTransfer, asset, fps);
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
  const tabStop = activeIdx >= 0 ? activeIdx : 0;
  // The drawn window, plus the roving tab stop so Tab always finds a row.
  const drawn: number[] = [];
  for (let i = rows.start; i < rows.end; i++) drawn.push(i);
  if (visible.length > 0 && (tabStop < rows.start || tabStop >= rows.end)) drawn.push(tabStop);
  const heading = folderId === null ? "All media" : (folders.find((f) => f.id === folderId)?.name ?? "All media");

  return (
    <div
      className={[styles.panel, dropping && styles.dropping].filter(Boolean).join(" ")}
      onDragOver={onPanelDragOver}
      onDragLeave={onPanelDragLeave}
      onDrop={onPanelDrop}
      data-dropping={dropping || undefined}
    >
      <div className={styles.header}>
        <h2 className={styles.title}>Media</h2>
        <div className={styles.headerActions}>
          <Button compact onClick={openPicker} disabled={importing !== null}>
            Import
          </Button>
          <IconButton id={MEDIA_COLLAPSE_ID} label="Collapse left panel" onClick={collapse}>
            <PanelLeftClose size={16} />
          </IconButton>
        </div>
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
      </div>

      {(importing || shown) && (
        <div className={styles.importStatus} role="status" aria-live="polite">
          {importing}
          {!importing && shown && shown.imported.length > 0 && `Imported ${plural(shown.imported.length, "file", "files")}.`}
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

      <div className={`${styles.search} wrapped-field`}>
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

      <div className={styles.filters}>
        <ChoiceMenu
          label="Type filter"
          open={menu === "type"}
          onOpen={() => setMenu(menu === "type" ? null : "type")}
          onClose={() => setMenu(null)}
          value={type}
          labels={TYPE_LABELS}
          onChange={(v) => {
            setType(v);
            setMenu(null);
          }}
        />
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
      </div>

      <ul className={styles.folders} aria-label="Folders">
        <li>
          <button type="button" className={styles.folder} aria-pressed={folderId === null} onClick={() => setFolderId(null)}>
            <Folder size={16} aria-hidden />
            <span className={styles.folderName}>All media</span>
            <span className={styles.count}>{media.length}</span>
          </button>
        </li>
        {folders.map((f) => (
          <li key={f.id}>
            <button type="button" className={styles.folder} aria-pressed={folderId === f.id} onClick={() => setFolderId(f.id)}>
              <Folder size={16} aria-hidden />
              <span className={styles.folderName}>{f.name}</span>
              <span className={styles.count}>{media.filter((m) => m.folderId === f.id).length}</span>
            </button>
          </li>
        ))}
      </ul>

      <div className={styles.listHeading}>
        <span id="media-list-heading">{heading}</span>
        <span className={styles.legend}>
          <Check size={12} aria-hidden /> on timeline
        </span>
      </div>

      <ImportTiles />

      {visible.length === 0 ? (
        hasTiles ? null : <p className={styles.empty}>
          {media.length === 0 ? "No media yet. Import files or drop them here." : query ? `Nothing matches “${query.trim()}”.` : "Nothing here with these filters."}
        </p>
      ) : (
        <div
          ref={listRef}
          className={styles.list}
          role="listbox"
          aria-labelledby="media-list-heading"
          onKeyDown={onListKey}
          onScroll={(e) => {
            if (open) listScroll.current = e.currentTarget.scrollTop;
            rows.onScroll();
          }}
        >
          <div className={styles.window} style={{ height: rows.totalHeight }}>
            {drawn.map((i) => {
              const m = visible[i]!;
              return (
                <MediaRow
                  key={m.id}
                  top={i * ROW_PITCH}
                  position={i + 1}
                  setSize={visible.length}
                  asset={m}
                  fps={fps}
                  selected={m.id === selectedAssetId}
                  inSource={playTarget === "source" && sourceAssetId === m.id}
                  used={used.has(m.id)}
                  tabIndex={i === tabStop ? 0 : -1}
                  onClick={() => preview(m.id)}
                  onDragStart={(e) => onDragStart(e, m)}
                />
              );
            })}
          </div>
        </div>
      )}

      {dropping && <div className={styles.dropHint} aria-hidden>Drop to import</div>}
    </div>
  );
}

function MediaRow({
  top,
  position,
  setSize,
  asset,
  fps,
  selected,
  inSource,
  used,
  tabIndex,
  onClick,
  onDragStart,
}: {
  top: number;
  position: number;
  setSize: number;
  asset: MediaAsset;
  fps: number;
  selected: boolean;
  inSource: boolean;
  used: boolean;
  tabIndex: number;
  onClick: () => void;
  onDragStart: (e: DragEvent<HTMLDivElement>) => void;
}) {
  const problem = asset.status === "missing" || asset.status === "failed";
  const meta = problem
    ? (asset.statusDetail ?? (asset.status === "missing" ? "File is missing." : "Couldn't be read."))
    : asset.status === "analyzing"
      ? "Analyzing…"
      : formatDuration(asset.duration, fps);
  return (
    <div
      role="option"
      aria-selected={selected}
      aria-posinset={position}
      aria-setsize={setSize}
      style={{ top }}
      tabIndex={tabIndex}
      data-asset-id={asset.id}
      className={[styles.row, problem && styles.problem].filter(Boolean).join(" ")}
      draggable={!problem}
      onClick={onClick}
      onDragStart={onDragStart}
      title={asset.name}
    >
      <Thumb asset={asset} />
      <span className={styles.rowText}>
        <span className={styles.rowName}>{asset.name}</span>
        <span className={[styles.rowMeta, problem && styles.rowError].filter(Boolean).join(" ")}>
          {problem && <CircleAlert size={12} aria-hidden />}
          {meta}
          {inSource && <span className="visually-hidden">, in the viewer</span>}
        </span>
      </span>
      {used && (
        <span className={styles.used} title="Used on the timeline">
          <Check size={14} aria-hidden />
          <span className="visually-hidden">On timeline</span>
        </span>
      )}
    </div>
  );
}

function Thumb({ asset }: { asset: MediaAsset }) {
  const [broken, setBroken] = useState(false);
  if (asset.kind === "audio") {
    return (
      <span className={[styles.thumb, styles.audioThumb].join(" ")} aria-hidden>
        <Music size={16} />
      </span>
    );
  }
  return (
    <span className={styles.thumb} aria-hidden>
      {asset.thumbnailUrl && !broken && <img src={asset.thumbnailUrl} alt="" draggable={false} onError={() => setBroken(true)} />}
    </span>
  );
}

function ChoiceMenu<K extends string>({
  label,
  open,
  onOpen,
  onClose,
  value,
  labels,
  onChange,
}: {
  label: string;
  open: boolean;
  onOpen: () => void;
  onClose: () => void;
  value: K;
  labels: Record<K, string>;
  onChange: (v: K) => void;
}) {
  return (
    <Popover
      open={open}
      onClose={onClose}
      placement="below"
      label={label}
      trigger={
        <button type="button" className={styles.dropdown} aria-haspopup="dialog" aria-expanded={open} data-popover-trigger onClick={onOpen} aria-label={`${label}: ${labels[value]}`}>
          {labels[value]}
          <ChevronDown size={14} aria-hidden />
        </button>
      }
    >
      <div className={styles.menu}>
        {(Object.keys(labels) as K[]).map((k) => (
          <button key={k} type="button" className={styles.menuItem} aria-pressed={k === value} onClick={() => onChange(k)}>
            <span className={styles.checkSlot}>{k === value && <Check size={14} aria-hidden />}</span>
            {labels[k]}
          </button>
        ))}
      </div>
    </Popover>
  );
}

/** Custom drag card: thumb + name + "8 s · no sound". */
function setDragImage(dt: DataTransfer, asset: MediaAsset, fps: number) {
  if (typeof dt.setDragImage !== "function") return;
  const card = document.createElement("div");
  card.className = styles.dragCard ?? "";
  if (asset.thumbnailUrl && asset.kind !== "audio") {
    const img = document.createElement("img");
    img.src = asset.thumbnailUrl;
    img.alt = "";
    card.appendChild(img);
  }
  const text = document.createElement("div");
  const name = document.createElement("strong");
  name.textContent = asset.name;
  const meta = document.createElement("span");
  meta.textContent = `${formatDuration(asset.duration, fps)}${asset.kind !== "audio" && !asset.hasAudio ? " · no sound" : ""}`;
  text.append(name, meta);
  card.appendChild(text);
  document.body.appendChild(card);
  dt.setDragImage(card, 16, 16);
  setTimeout(() => card.remove(), 0);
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
