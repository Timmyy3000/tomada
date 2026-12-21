import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { CircleCheck, Keyboard, Palette as PaletteIcon, Search, X } from "lucide-react";
import { IconButton } from "../../components/Button";
import { useEditor, useEditorApi, type SettingsPage, type Theme } from "../../state/store";
import { useResolvedDark, useSwitchTheme } from "../../app/themeTransition";
import { REFERENCE_TABS, referenceRows, spacedKey, type ReferenceTab, type Shortcut } from "../shortcuts/shortcuts";
import { PALETTES, SWATCHES } from "./palettes";
import styles from "./SettingsDialog.module.css";

/** Ctrl+, (Cmd+, on a Mac) opens Settings, unless another dialog is open. */
export function isSettingsKey(e: Pick<globalThis.KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">): boolean {
  return e.key === "," && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey;
}

/** Owns Ctrl+, and shows Settings while the store says it is open. Mounted once, above Home and the editor. */
export function SettingsHost() {
  const page = useEditor((s) => s.settings);
  const api = useEditorApi();
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (!isSettingsKey(e) || e.defaultPrevented || api.getState().settings) return;
      if (document.querySelector('[aria-modal="true"]')) return;
      e.preventDefault();
      api.getState().openSettings();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [api]);
  if (!page) return null;
  return <SettingsDialog page={page} onPage={(p) => api.getState().openSettings(p)} onClose={() => api.getState().closeSettings()} />;
}

const PAGES: { id: SettingsPage; label: string; icon: typeof Keyboard }[] = [
  { id: "general", label: "General", icon: PaletteIcon },
  { id: "shortcuts", label: "Keyboard shortcuts", icon: Keyboard },
];

const FOCUSABLE = 'button:not(:disabled):not([tabindex="-1"]), input:not([type="radio"]), input[type="radio"]:checked, [tabindex="0"]';

/** Settings (24A–G): a modal with its pages on the left. Escape closes it and focus returns to where it was. */
export function SettingsDialog({ page, onPage, onClose }: { page: SettingsPage; onPage: (p: SettingsPage) => void; onClose: () => void }) {
  const titleId = useId();
  const boxRef = useRef<HTMLDivElement>(null);
  // Read during the first render, before anything in the dialog takes focus.
  const [returnTo] = useState(() => (document.activeElement instanceof HTMLElement ? document.activeElement : null));
  const close = () => {
    onClose();
    if (returnTo?.isConnected) returnTo.focus();
  };
  const closeRef = useRef(close);
  closeRef.current = close;
  useEffect(() => {
    boxRef.current?.querySelector<HTMLElement>('[aria-current="page"]')?.focus();
  }, []);
  // If focus ever falls to <body>, the editor's window key handlers must still not act behind the dialog.
  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      const box = boxRef.current;
      if (!box || (e.target instanceof Node && box.contains(e.target))) return;
      e.stopPropagation();
      e.preventDefault();
      if (e.key === "Escape") closeRef.current();
      else if (e.key === "Tab") box.querySelector<HTMLElement>(FOCUSABLE)?.focus();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    // The editor's own keys (J/K/L, S, Delete…) don't act behind Settings.
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      close();
      return;
    }
    if (e.key !== "Tab") return;
    const focusables = [...(boxRef.current?.querySelectorAll<HTMLElement>(FOCUSABLE) ?? [])];
    const i = focusables.indexOf(document.activeElement as HTMLElement);
    const next = focusables[(i + (e.shiftKey ? -1 : 1) + focusables.length) % focusables.length];
    e.preventDefault();
    next?.focus();
  };
  return (
    <div className={styles.scrim} onPointerDown={(e) => e.target === e.currentTarget && close()}>
      <div ref={boxRef} className={styles.box} role="dialog" aria-modal="true" aria-labelledby={titleId} onKeyDown={onKeyDown}>
        <nav className={styles.nav} aria-label="Settings pages">
          <h2 id={titleId} className={styles.title}>
            Settings
          </h2>
          <p className={styles.navGroup}>App</p>
          {PAGES.map((p) => (
            <button key={p.id} type="button" className={styles.navItem} aria-current={p.id === page ? "page" : undefined} onClick={() => onPage(p.id)}>
              <p.icon size={16} aria-hidden />
              {p.label}
            </button>
          ))}
        </nav>
        <main className={styles.main}>
          <IconButton label="Close" className={styles.close} onClick={close}>
            <X size={16} />
          </IconButton>
          {page === "general" ? <General /> : <Shortcuts />}
        </main>
      </div>
    </div>
  );
}

const APPEARANCES: { value: Theme; label: string }[] = [
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
  { value: "system", label: "Follow system" },
];

function General() {
  const theme = useEditor((s) => s.theme);
  const palette = useEditor((s) => s.palette);
  const setPalette = useEditor((s) => s.setPalette);
  const switchTheme = useSwitchTheme();
  const mode = useResolvedDark(theme) ? "dark" : "light";
  const appearanceId = useId();
  const paletteId = useId();
  return (
    <>
      <h2 className={styles.pageTitle}>General</h2>
      <section className={styles.section}>
        <h3 id={appearanceId} className={styles.sectionTitle}>
          Appearance
        </h3>
        <div role="radiogroup" aria-labelledby={appearanceId} className={styles.appearances}>
          {APPEARANCES.map((a) => (
            <label key={a.value} className={styles.choice}>
              <input type="radio" className={styles.choiceInput} name="appearance" checked={theme === a.value} onChange={() => switchTheme(a.value)} />
              <span className={styles.look} data-look={a.value} aria-hidden>
                <span className={styles.lookSide} />
                <span className={styles.lookViewer} />
                <span className={styles.lookDock} />
                <span className={styles.lookTimeline}>
                  <span />
                  <span />
                </span>
              </span>
              <span className={styles.choiceLabel}>
                {a.label}
                {theme === a.value && <CircleCheck size={16} aria-hidden className={styles.check} />}
              </span>
            </label>
          ))}
        </div>
      </section>
      <hr className={styles.rule} />
      <section className={styles.section}>
        <h3 id={paletteId} className={styles.sectionTitle}>
          Colour theme
        </h3>
        <div role="radiogroup" aria-labelledby={paletteId} className={styles.palettes}>
          {PALETTES.map((p) => {
            const [panel, hover, accent] = SWATCHES[p.id][mode];
            return (
              <label key={p.id} className={styles.choice}>
                <input type="radio" className={styles.choiceInput} name="palette" checked={palette === p.id} onChange={() => setPalette(p.id)} />
                <span className={styles.swatch} style={{ background: panel }} aria-hidden>
                  <span style={{ background: hover }} />
                  <span style={{ background: hover }} />
                  <span style={{ background: accent }} />
                </span>
                <span className={styles.choiceLabel}>
                  {p.label}
                  {palette === p.id && <CircleCheck size={16} aria-hidden className={styles.check} />}
                </span>
              </label>
            );
          })}
        </div>
      </section>
    </>
  );
}

/** Whether a reference row matches a search, by its name or any of its keys ("ctrl+k" or "ctrl + k"). */
export function matchesShortcut(s: Shortcut, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return s.action.toLowerCase().includes(q) || s.keys.some((k) => k.toLowerCase().includes(q) || spacedKey(k).toLowerCase().includes(q));
}

function Shortcuts() {
  const [query, setQuery] = useState("");
  const [tab, setTab] = useState<ReferenceTab>("Editing");
  const searchRef = useRef<HTMLInputElement>(null);
  const tabsRef = useRef<HTMLDivElement>(null);
  const baseId = useId();
  const searching = query.trim() !== "";
  const results = REFERENCE_TABS.map((t) => ({ tab: t, rows: referenceRows(t).filter((s) => matchesShortcut(s, query)) })).filter((g) => g.rows.length > 0);
  const clear = () => {
    setQuery("");
    searchRef.current?.focus();
  };
  const onTabKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const i = REFERENCE_TABS.indexOf(tab);
    const to = e.key === "ArrowRight" ? i + 1 : e.key === "ArrowLeft" ? i - 1 : e.key === "Home" ? 0 : e.key === "End" ? REFERENCE_TABS.length - 1 : null;
    if (to === null) return;
    e.preventDefault();
    const next = REFERENCE_TABS[(to + REFERENCE_TABS.length) % REFERENCE_TABS.length]!;
    setTab(next);
    tabsRef.current?.querySelector<HTMLElement>(`[data-tab="${next}"]`)?.focus();
  };
  return (
    <>
      <h2 className={styles.pageTitle}>Keyboard shortcuts</h2>
      <div className={styles.search}>
        <Search size={16} aria-hidden />
        <input
          ref={searchRef}
          type="search"
          aria-label="Search shortcuts"
          placeholder="Search shortcuts"
          value={query}
          onChange={(e) => setQuery(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && query) {
              e.stopPropagation();
              e.preventDefault();
              setQuery("");
            }
          }}
        />
        {query && (
          <IconButton label="Clear search" className={styles.clear} onClick={clear}>
            <X size={14} />
          </IconButton>
        )}
      </div>
      {searching ? (
        results.length === 0 ? (
          <div className={styles.empty}>
            <p className={styles.emptyTitle}>No shortcuts match “{query.trim()}”</p>
            <button type="button" className={styles.link} onClick={clear}>
              Clear search
            </button>
          </div>
        ) : (
          <div className={styles.results} role="region" aria-label="Matching shortcuts" tabIndex={0}>
            {results.map((g) => (
              <section key={g.tab}>
                <h3 className={styles.resultTitle}>{g.tab}</h3>
                <ShortcutTable rows={g.rows} caption={g.tab} head={false} />
              </section>
            ))}
          </div>
        )
      ) : (
        <>
          <div ref={tabsRef} role="tablist" aria-label="Shortcut categories" className={styles.tabs} onKeyDown={onTabKey}>
            {REFERENCE_TABS.map((t) => (
              <button
                key={t}
                type="button"
                role="tab"
                id={`${baseId}-${t}`}
                data-tab={t}
                aria-selected={t === tab}
                aria-controls={`${baseId}-panel`}
                tabIndex={t === tab ? 0 : -1}
                className={styles.tab}
                onClick={() => setTab(t)}
              >
                {t}
              </button>
            ))}
          </div>
          <div id={`${baseId}-panel`} role="tabpanel" aria-labelledby={`${baseId}-${tab}`} className={styles.results} tabIndex={0}>
            <ShortcutTable rows={referenceRows(tab)} caption={tab} head />
          </div>
        </>
      )}
    </>
  );
}

function ShortcutTable({ rows, caption, head }: { rows: Shortcut[]; caption: string; head: boolean }) {
  return (
    <table className={styles.table}>
      <caption className="visually-hidden">{caption} shortcuts</caption>
      {/* Widths here, so a table without a visible header row lines up with one that has it. */}
      <colgroup>
        <col className={styles.colAction} />
        <col />
        <col />
      </colgroup>
      <thead className={head ? undefined : "visually-hidden"}>
        <tr>
          <th scope="col">Action</th>
          <th scope="col">Primary</th>
          <th scope="col">Alternate</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((s) => (
          <tr key={s.action}>
            <th scope="row">{s.action}</th>
            <td>{spacedKey(s.keys[0] ?? "")}</td>
            <td className={styles.alternate}>{s.keys[1] ? spacedKey(s.keys[1]) : ""}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
