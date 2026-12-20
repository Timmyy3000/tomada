import { createPortal } from "react-dom";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type DragEvent, type KeyboardEvent } from "react";
import { Check, ChevronDown, CircleAlert, Film, Folder, ImageOff, Music, PanelLeftClose, Search, X } from "lucide-react";
import { Button, IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { DND_ASSET, type AssetDragPayload } from "../../domain/dnd";
import { formatDuration } from "../../domain/time";
import type { Id, MediaAsset, MediaKind } from "../../domain/types";
import type { ImportResult } from "../../adapter/client";
import { selectUsedAssetIds, useEditor, useEditorApi } from "../../state/store";
import { useHeaderSlots } from "../../app/layout/headerSlots";
import { MEDIA_COLLAPSE_ID, RAIL_MEDIA_ID, setMediaCollapsed, useMediaOpen } from "./ToolRail";
import styles from "./MediaPanel.module.css";
import { posterUrl, usePoster } from "./posters";
import { UnplayableMark } from "./UnplayableMark";

type TypeFilter = "all" | MediaKind;
type SortKey = "added" | "name" | "duration";

const TYPE_LABELS: Record<TypeFilter, string> = { all: "All types", video: "Video", audio: "Audio", image: "Image" };
const SORT_LABELS: Record<SortKey, string> = { added: "Date added", name: "Name", duration: "Duration" };

const hasFiles = (dt: DataTransfer) => Array.from(dt.types).includes("Files") && !Array.from(dt.types).includes(DND_ASSET);
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
/** How long "Imported 2 files." stays when nothing else happens. */
const NOTICE_MS = 4000;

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
  const [menu, setMenu] = useState<"type" | "sort" | null>(null);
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

  // Linked selection: a clip picked on the timeline highlights its source here. A pick made
  // while the panel was hidden is scrolled to on reopen (after the restored offset); an
  // unchanged selection leaves the restored offset alone.
  const scrolledTo = useRef<Id | null>(null);
  useEffect(() => {
    if (!open || !selectedAssetId || scrolledTo.current === selectedAssetId) return;
    scrolledTo.current = selectedAssetId;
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
    <Button compact onClick={openPicker} disabled={importing !== null}>
      Import
    </Button>
  );

  const preview = (id: Id) => {
    const s = api.getState();
    s.selectAsset(id);
    s.previewSource(id);
  };

  const focusRow = (id: Id) => listRef.current?.querySelector<HTMLElement>(`[data-asset-id="${CSS.escape(id)}"]`)?.focus();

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
    focusRow(target.id);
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
  const heading = folderId === null ? "All media" : (folders.find((f) => f.id === folderId)?.name ?? "All media");

  return (
    <div
      className={[styles.panel, dropping && styles.dropping].filter(Boolean).join(" ")}
      onDragOver={onPanelDragOver}
      onDragLeave={onPanelDragLeave}
      onDrop={onPanelDrop}
      data-dropping={dropping || undefined}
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

      {visible.length === 0 ? (
        <p className={styles.empty}>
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
          }}
        >
          {visible.map((m, i) => (
            <MediaRow
              key={m.id}
              asset={m}
              fps={fps}
              selected={m.id === selectedAssetId}
              inSource={playTarget === "source" && sourceAssetId === m.id}
              used={used.has(m.id)}
              tabIndex={i === tabStop ? 0 : -1}
              onClick={() => preview(m.id)}
              onDragStart={(e) => onDragStart(e, m)}
            />
          ))}
        </div>
      )}

      {dropping && <div className={styles.dropHint} aria-hidden>Drop to import</div>}
    </div>
  );
}

function MediaRow({
  asset,
  fps,
  selected,
  inSource,
  used,
  tabIndex,
  onClick,
  onDragStart,
}: {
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
      tabIndex={tabIndex}
      data-asset-id={asset.id}
      className={[styles.row, problem && styles.problem].filter(Boolean).join(" ")}
      draggable={!problem}
      onClick={onClick}
      onDragStart={onDragStart}
      title={asset.name}
    >
      <Thumb asset={asset} duration={formatDuration(asset.duration, fps)} />
      <span className={styles.rowText}>
        <span className={styles.rowName}>{asset.name}</span>
        <span className={[styles.rowMeta, problem && styles.rowError].filter(Boolean).join(" ")}>
          {problem && <CircleAlert size={12} aria-hidden />}
          {meta}
          <UnplayableMark asset={asset} className={styles.unplayable} />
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

function Thumb({ asset, duration }: { asset: MediaAsset; duration: string }) {
  const poster = usePoster(asset);
  const [broken, setBroken] = useState<string | null>(null);
  if (poster.state === "audio") {
    return (
      <span className={[styles.thumb, styles.audioThumb].join(" ")} aria-hidden>
        <Music size={16} />
      </span>
    );
  }
  const state = poster.state === "ready" && broken === poster.url ? "failed" : poster.state;
  return (
    <span className={styles.thumb} data-state={state} aria-hidden title={state === "failed" ? "No preview" : undefined}>
      {poster.state === "ready" && state === "ready" && <img src={poster.url} alt="" draggable={false} onError={() => setBroken(poster.url)} />}
      {state === "loading" && (
        <>
          <Film size={14} />
          <span className={styles.thumbDuration}>{duration}</span>
        </>
      )}
      {state === "failed" && (
        <>
          <ImageOff size={12} />
          <span className={styles.thumbLabel}>No preview</span>
        </>
      )}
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
  const poster = posterUrl(asset);
  if (poster) {
    const img = document.createElement("img");
    img.src = poster;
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
