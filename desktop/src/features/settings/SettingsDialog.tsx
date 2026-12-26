import { useEffect, useId, useReducer, useRef, useState } from "react";
import { Activity, Clapperboard, Info, Keyboard, MessageSquare, Palette as PaletteIcon, Search, X } from "lucide-react";
import { COMPUTER } from "../../platform";
import { Button, IconButton } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { OverlayScroll } from "../../components/OverlayScroll";
import { Switch } from "../../components/Switch";
import { Tabs } from "../../components/Tabs";
import { isNativeWindows } from "../../components/WindowControls";
import { TextField } from "../../components/TextField";
import { draftOf, patchOf } from "../home/projectSettings";
import { useProjectForm } from "../home/ProjectSettingsDialog";
// Nightly while Tomada is in alpha, as tauri.release.conf.json packs it. The first Stable takes icons/128x128.png.
import appIcon from "../../../src-tauri/icons/nightly/128x128.png";
import { version } from "../../../package.json";
import { chatWorks, useEditor, useEditorApi, type AgentProviderId, type SettingsPage, type Theme } from "../../state/store";
import { PROVIDER_LABEL } from "../../adapter/agent";
import { isTauri, openLogFolder, openReleasePage, setVideoSetting, videoSetting } from "../../adapter/host/host";
import { setLivePreview, useLivePreviewOn } from "../../live/setting";
import { useResolvedDark, useSwitchTheme } from "../../app/themeTransition";
import { REFERENCE_TABS, referenceRows, spacedKey, type ReferenceTab, type Shortcut } from "../shortcuts/shortcuts";
import { relativeDay } from "../home/homeLogic";
import { Monitoring } from "./Monitoring";
import { PALETTES, SWATCHES, TILES } from "./palettes";
import { openChatSetup } from "../chat-setup/store";
import { dropUpdate, install, learnPossible, look, setAuto, update, useDailyLook, useNewer, useUpdates } from "./updates";
import styles from "./SettingsDialog.module.css";

/** Ctrl+, (Cmd+, on a Mac) opens Settings, unless another dialog is open. */
export function isSettingsKey(e: Pick<globalThis.KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">): boolean {
  return e.key === "," && (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey;
}

/** Owns Ctrl+, and shows Settings while the store says it is open. Mounted once, above Home and the editor. */
export function SettingsHost() {
  const page = useEditor((s) => s.settings);
  const api = useEditorApi();
  useDailyLook();
  const project = useEditor((s) => (s.screen === "editor" ? s.project?.id : undefined));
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
  // Another project, another dialog: what was typed for one is never shown with, or saved into, the next.
  return <SettingsDialog key={project ?? ""} page={page} onPage={(p) => api.getState().openSettings(p)} onClose={() => api.getState().closeSettings()} />;
}

const PAGES: { id: SettingsPage; label: string; icon: typeof Keyboard }[] = [
  { id: "general", label: "General", icon: PaletteIcon },
  { id: "providers", label: "Chat", icon: MessageSquare },
  { id: "shortcuts", label: "Keyboard shortcuts", icon: Keyboard },
  { id: "monitoring", label: "Monitoring", icon: Activity },
  { id: "about", label: "About", icon: Info },
];

/** Settings: a dialog with its pages on the left. The open project's page comes first. */
export function SettingsDialog({ page, onPage, onClose }: { page: SettingsPage; onPage: (p: SettingsPage) => void; onClose: () => void }) {
  const api = useEditorApi();
  const project = useEditor((s) => (s.screen === "editor" ? s.project : null));
  // Here and not on the page, so what was typed stays while another page is looked at.
  const [start] = useState(() => draftOf(project?.name ?? "", project?.sequence));
  const form = useProjectForm({
    mode: "edit",
    initial: start,
    onSubmit: async (d) => {
      await api.getState().saveSettings(patchOf(start, d));
      onClose();
    },
    onClose,
  });
  const newer = useNewer();
  // Only the installed app can ask Windows, and only Windows is asked so far.
  const known = PAGES.filter((p) => p.id !== "monitoring" || isNativeWindows());
  const pages = project ? [{ id: "project" as const, label: "Project", icon: Clapperboard }, ...known] : known;
  const at = pages.some((p) => p.id === page) ? page : "general";
  const close = project ? form.dismiss : onClose;
  return (
    <>
      <DialogFrame title="Settings" bare width={920} height={640} onClose={close}>
        <div className={styles.layout}>
          <nav className={styles.nav} aria-label="Settings pages">
            <h2 className={styles.title}>Settings</h2>
            {pages.map((p) => (
              <button
                key={p.id}
                type="button"
                className={styles.navItem}
              data-apart={p.id === "project" || undefined}
                aria-current={p.id === at ? "page" : undefined}
                data-first={p.id === at || undefined}
                onClick={() => onPage(p.id)}
              >
                <p.icon size={16} aria-hidden />
                {p.label}
                {p.id === "about" && newer && <span className={styles.newer} role="img" aria-label="A new version is out" />}
              </button>
            ))}
          </nav>
          <main className={styles.main}>
            <div className={styles.head}>
              <h2 className={styles.pageTitle}>{pages.find((p) => p.id === at)?.label}</h2>
              <IconButton label="Close" data-close onClick={close}>
                <X size={18} />
              </IconButton>
            </div>
            <OverlayScroll wrapperClassName={styles.scroll} className={styles.body}>
              {at === "project" ? form.fields : at === "general" ? <General /> : at === "providers" ? <Providers /> : at === "monitoring" ? <Monitoring /> : at === "about" ? <About /> : <Shortcuts />}
            </OverlayScroll>
            {at === "project" && <div className={styles.foot}>{form.footer}</div>}
          </main>
        </div>
      </DialogFrame>
      {project && form.question}
    </>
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
  const paletteId = useId();
  return (
    <>
      <div className={styles.row}>
        <span className={styles.rowLabel}>Appearance</span>
        <Tabs choice label="Appearance" className={styles.appearance} value={theme} options={APPEARANCES} onChange={switchTheme} />
      </div>
      <section>
        <h3 id={paletteId} className={styles.themeLabel}>
          Colour theme
        </h3>
        <div role="radiogroup" aria-labelledby={paletteId} className={styles.palettes}>
          {PALETTES.map((p) => {
            const [panel, hover, accent] = SWATCHES[p.id][mode];
            const tile = TILES[p.id];
            const block = mode === "dark" ? tile.block : panel;
            const line = mode === "dark" ? tile.line : hover;
            return (
              <label key={p.id} className={styles.choice}>
                <input type="radio" className={styles.choiceInput} name="palette" checked={palette === p.id} onChange={() => setPalette(p.id)} />
                <span className={styles.swatch} style={{ background: tile[mode] }} aria-hidden>
                  <span style={{ background: block }} />
                  <span>
                    <span style={{ background: block }} />
                    <span style={{ background: block }}>
                      <span style={{ background: accent }} />
                      <span style={{ background: line }} />
                    </span>
                  </span>
                  <span style={{ background: block }} />
                </span>
                <span className={styles.choiceLabel}>{p.label}</span>
              </label>
            );
          })}
        </div>
      </section>
      <NewProjectsFolder />
      <LivePreview />
      <VideoWithoutCard />
    </>
  );
}

function About() {
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <>
      <div className={styles.about}>
        <img src={appIcon} alt="" width={52} height={52} />
        <div className={styles.aboutText}>
          <p className={`selectable ${styles.version}`}>Tomada Nightly {version}</p>
          {isTauri() && <LastLook />}
        </div>
        {isTauri() && <LookButton />}
      </div>
      {isTauri() && <NewVersion />}
      {isTauri() && (
        <section>
          <Button onClick={() => void openLogFolder().then(() => setProblem(null), (e: Error) => setProblem(e.message))}>Open log folder</Button>
          <p className={styles.help}>The log stays on this {COMPUTER}. It says what the preview and the engine did and when, never the names of your files or words from your projects.</p>
          {problem && (
            <p role="alert" className={styles.problem}>
              {problem}
            </p>
          )}
        </section>
      )}
    </>
  );
}

const lower = (s: string) => s.charAt(0).toLowerCase() + s.slice(1);

/** What the last look found, and when it was. */
function LastLook() {
  const { checked, looking, failed } = useUpdates();
  const newer = useNewer();
  const when = checked === null ? null : `checked ${lower(relativeDay(checked))} at ${new Date(checked).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}`;
  const says = looking
    ? "Checking for a new version…"
    : failed
      ? "GitHub didn’t answer. Try again when you’re online."
      : when
        ? `${newer ? `${newer.version} is out` : "Up to date"}, ${when}`
        : "Not checked for a new version yet";
  return (
    <p className={styles.look} role="status">
      {says}
    </p>
  );
}

function LookButton() {
  const looking = useUpdates((s) => s.looking);
  return (
    <Button disabled={looking} onClick={() => void look()}>
      Check for updates
    </Button>
  );
}

const TROUBLE = {
  offline: "The download broke off. Nothing was changed. Try again when you’re online.",
  missing: "This version can’t be installed from here. Get it from the download page.",
  wrong: "The download isn’t the file we made, so Tomada threw it away. Nothing was changed. Try again, or get it from the download page.",
};

/** A newer version, all the way: downloaded, checked, and installed once nothing is under way. */
function Updating({ version }: { version: string }) {
  const step = useUpdates((s) => s.step);
  const api = useEditorApi();
  // Said again when an export, an agent's turn or a save begins or ends.
  const waits = useEditor((s) => s.busyWith());
  if (step?.at === "loading")
    return (
      <>
        <p role="status">Downloading, {step.percent}%</p>
        <progress className={styles.progress} aria-label={`Downloading Tomada ${version}`} max={100} value={step.percent} />
        <Button onClick={dropUpdate}>Stop</Button>
      </>
    );
  if (step?.at === "ready" || step?.at === "installing")
    return (
      <>
        <p role="status">
          {step.at === "installing"
            ? "Closing Tomada to install it…"
            : step.refused
              ? "Windows didn’t let Tomada install it. That can be Smart App Control, or a rule on this PC, because Tomada isn’t signed yet. Nothing was changed. You can keep using this version."
              : waits
                ? `Ready to install. ${waits}`
                : "Ready to install. Tomada closes, installs it and opens again. Your projects and settings stay."}
        </p>
        <div className={styles.acts}>
          <Button variant="primary" disabled={step.at === "installing" || !!waits} onClick={() => void install(() => api.getState().settle(), () => api.getState().busyWith())}>
            {step.at === "ready" && step.refused ? "Try again" : "Install and restart"}
          </Button>
          <Button disabled={step.at === "installing"} onClick={dropUpdate}>
            Not now
          </Button>
        </div>
      </>
    );
  return (
    <>
      {step?.at === "failed" && (
        <p role="alert" className={styles.problem}>
          {TROUBLE[step.why]}
        </p>
      )}
      <Button variant="primary" onClick={() => void update(version)}>
        {step ? "Try again" : "Update"}
      </Button>
    </>
  );
}

/** The newer version that is out, and whether Tomada looks for one by itself. */
function NewVersion() {
  const newer = useNewer();
  const { possible, step, before } = useUpdates();
  useEffect(() => void learnPossible(), []);
  const page = (version: string) => void openReleasePage(version).then(() => setProblem(null), (e: Error) => setProblem(e.message));
  const auto = useUpdates((s) => s.auto);
  const [problem, setProblem] = useState<string | null>(null);
  return (
    <>
      {newer && (
        <section className={styles.release} aria-label={`Tomada ${newer.version}`}>
          <div>
            <h3>Tomada {newer.version}</h3>
            {newer.says && <p className="selectable">{newer.says}</p>}
            {problem && (
              <p role="alert" className={styles.problem}>
                {problem}
              </p>
            )}
          </div>
          <div className={styles.way}>
            {possible && <Updating version={newer.version} />}
            {(!possible || step?.at === "failed" || (step?.at === "ready" && step.refused)) && (
              <Button variant={possible ? "secondary" : "primary"} onClick={() => page(newer.version)}>
                Open download page
              </Button>
            )}
          </div>
        </section>
      )}
      <section>
        <div className={styles.switchLine}>
          <span>Look for a new version once a day</span>
          <Switch label="Look for a new version once a day" checked={auto} onChange={setAuto} />
        </div>
        <p className={styles.help}>Tomada asks GitHub which versions there are, and sends nothing about you or your projects. It never downloads or installs anything by itself.</p>
        {possible && before && (
          <p className={styles.help}>
            Trouble with this version? <button type="button" className={styles.back} onClick={() => page(before)}>Get {before}</button> and install it over this one. A project you changed in this version may not open in {before}.
          </p>
        )}
      </section>
    </>
  );
}

/** Desktop app only: the demo has no engine to draw it. */
function LivePreview() {
  const on = useLivePreviewOn();
  const id = useId();
  if (!isTauri()) return null;
  return (
    <section className={styles.row} aria-labelledby={id}>
      <h3 id={id} className={styles.rowLabel}>
        Preview
      </h3>
      <div className={styles.folderBox}>
        <div className={styles.switchLine}>
          <span>Live preview</span>
          <Switch label="Live preview" checked={on} onChange={setLivePreview} />
        </div>
        <p className={styles.help}>Shows text, graphics and effects as you play, with nothing to prepare first. If the preview gives you trouble, turn this off. Tomada then prepares it in parts, as before.</p>
      </div>
    </section>
  );
}

const WITHOUT_CARD = "Play video without the graphics card";

/** For a screen that flickers or goes black while a film plays. Desktop app on Windows only. */
function VideoWithoutCard() {
  const [setting, setSetting] = useState<{ saved: boolean; now: boolean } | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const id = useId();
  useEffect(() => {
    let here = true;
    void videoSetting().then((s) => here && setSetting(s));
    return () => {
      here = false;
    };
  }, []);
  if (!setting) return null;
  const choose = async (saved: boolean) => {
    setProblem(null);
    try {
      await setVideoSetting(saved);
      setSetting({ ...setting, saved });
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <section className={styles.row} aria-labelledby={id}>
      <h3 id={id} className={styles.rowLabel}>
        Video
      </h3>
      <div className={styles.folderBox}>
        <div className={styles.switchLine}>
          <span>{WITHOUT_CARD}</span>
          <Switch label={WITHOUT_CARD} checked={setting.saved} onChange={(on) => void choose(on)} />
        </div>
        <p className={styles.help}>
          Try this if your screen flickers or goes black while a film plays. It gives the processor more work. HEVC video, which many phones record, then can’t play as a file on its own. On the timeline and in exports it still shows.
        </p>
        {setting.saved !== setting.now && (
          <p role="status" className={styles.help}>
            Close Tomada and start it again to use this.
          </p>
        )}
        {problem && (
          <p role="alert" className={styles.problem}>
            {problem}
          </p>
        )}
      </div>
    </section>
  );
}

/** Where New project puts its file, on any drive. Desktop app only. */
function NewProjectsFolder() {
  const api = useEditorApi();
  const { client } = api.getState();
  const [, changed] = useReducer((n: number) => n + 1, 0);
  const [problem, setProblem] = useState<string | null>(null);
  const id = useId();
  if (!client.pickNewProjectsFolder) return null;
  const run = async (what: () => Promise<void>) => {
    setProblem(null);
    try {
      await what();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
    changed();
  };
  return (
    <section className={styles.row} aria-labelledby={id}>
      <h3 id={id} className={styles.rowLabel}>
        New projects
      </h3>
      <div className={styles.folderBox}>
        <p className={styles.folder}>{client.defaultFolder}</p>
        <div className={styles.folderButtons}>
          <Button onClick={() => void run(() => client.pickNewProjectsFolder!())}>Choose folder…</Button>
          {client.newProjectsElsewhere && (
            <Button variant="quiet" onClick={() => void run(() => client.resetNewProjectsFolder!())}>
              Use the Tomada folder
            </Button>
          )}
        </div>
        {problem && (
          <p role="alert" className={styles.problem}>
            {problem}
          </p>
        )}
      </div>
    </section>
  );
}

const PROVIDERS: AgentProviderId[] = ["claude", "codex"];

/**
 * Settings > Providers (24B, C, M): Tomada uses the providers installed and signed in on this PC, never a key of its
 * own, and never opens a login itself (decision 0041): the setup says how. Connecting only lets Tomada use one; disconnecting leaves its CLI signed in.
 * The way to that setup is always at the top, the one button for it: for the first time, for the other one, and to sign in again.
 */
function Providers() {
  const installed = useEditor((s) => s.connection?.installed);
  const providers = useEditor((s) => s.agentProviders);
  const setConnected = useEditor((s) => s.setProviderConnected);
  const programs = useEditor((s) => s.programs);
  const ownKey = useEditor((s) => !!s.connection?.models.some((m) => m.ownKey));
  const api = useEditorApi();
  const [looked, setLooked] = useState(false);
  // Also without a project, and again when the person comes back from installing one or signing in.
  useEffect(() => {
    const look = () => void Promise.all(PROVIDERS.map((id) => api.getState().lookAt(id))).then(() => setLooked(true));
    look();
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, [api]);
  const working = { claude: useEditor((s) => chatWorks(s, "claude")), codex: useEditor((s) => chatWorks(s, "codex")) };
  const works = PROVIDERS.filter((id) => working[id]);
  const other = PROVIDERS.find((id) => !works.includes(id));
  return (
    <>
      <section className={styles.setUp} data-quiet={works.length > 0 || undefined} aria-label="Setup">
        <p>
          {works.length === 0
            ? "Say what to change in your film, and the chat does it. Tomada shows you how to set it up, step by step."
            : other
              ? `Add ${PROVIDER_LABEL[other]}, or sign in with another account.`
              : "Sign in again, or with another account."}
        </p>
        <Button variant={works.length ? "secondary" : "primary"} onClick={() => openChatSetup()}>
          Set up the chat
        </Button>
      </section>
      <ul className={styles.providers}>
        {PROVIDERS.map((id) => {
          const label = PROVIDER_LABEL[id];
          const { connected } = providers[id];
          // Codex says no to people with a key or gateway of their own. In a film its list tells; else both are said.
          const unsure = id === "codex" && programs.codex?.signedIn === false && !providers.codex.signedOut && !ownKey;
          const signedOut = providers[id].signedOut || (connected && unsure);
          const there = programs[id]?.installed ?? installed?.[id];
          const looking = there === undefined && !looked;
          const missing = there === false;
          const status = looking ? "Looking for it…" : missing ? "Not installed" : !connected ? "Not connected" : signedOut ? (unsure ? "Not signed in, unless it uses a key of your own" : "Not signed in") : "Connected";
          const tone = status === "Connected" ? "ok" : looking || status === "Not connected" ? undefined : "warn";
          return (
            <li key={id} className={styles.provider}>
              <span className={styles.providerText}>
                <span className={styles.providerName}>{label}</span>
                <span className={styles.providerStatus} data-tone={tone}>
                  {status}
                </span>
              </span>
              {looking || missing ? null : !connected ? (
                <Button aria-label={`Connect ${label}`} onClick={() => setConnected(id, true)}>
                  Connect
                </Button>
              ) : (
                <>
                  {signedOut ? (
                    <Button aria-label={`Sign in to ${label}`} onClick={() => openChatSetup({ provider: id })}>
                      Sign in
                    </Button>
                  ) : (
                    <span id={`${id}-only`} className={styles.note}>
                      Tomada only
                    </span>
                  )}
                  <Button aria-label={`Disconnect ${label}`} aria-describedby={signedOut ? undefined : `${id}-only`} onClick={() => setConnected(id, false)}>
                    Disconnect
                  </Button>
                </>
              )}
            </li>
          );
        })}
      </ul>
      <p className={styles.lead}>The chat works with the ones connected here. Choose the model in the chat.</p>
    </>
  );
}

/** Whether a reference row matches a search, by its name or any of its keys ("ctrl+k" or "ctrl + k"). */
export function matchesShortcut(s: Shortcut, query: string): boolean {
  // "cmd+k" finds what is written with Ctrl here.
  const q = query.trim().toLowerCase().replace(/\b(cmd|command)\b/, "ctrl");
  if (!q) return true;
  return s.action.toLowerCase().includes(q) || s.keys.some((k) => k.toLowerCase().includes(q) || spacedKey(k).toLowerCase().includes(q));
}

function Shortcuts() {
  const [query, setQuery] = useState("");
  const [tab, setTab] = useState<ReferenceTab>("Editing");
  const searchRef = useRef<HTMLDivElement>(null);
  const baseId = useId();
  const searching = query.trim() !== "";
  const results = REFERENCE_TABS.map((t) => ({ tab: t, rows: referenceRows(t).filter((s) => matchesShortcut(s, query)) })).filter((g) => g.rows.length > 0);
  const clear = () => {
    setQuery("");
    searchRef.current?.querySelector("input")?.focus();
  };
  return (
    <>
      <div ref={searchRef} className={styles.search}>
        <TextField
          label="Search shortcuts"
          type="search"
          placeholder="Search by action or key"
          icon={<Search size={15} />}
          value={query}
          onChange={(e) => setQuery(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Escape" && query) {
              e.preventDefault();
              e.stopPropagation();
              setQuery("");
            }
          }}
        />
        {query && (
          <IconButton label="Clear search" onClick={clear}>
            <X size={15} />
          </IconButton>
        )}
      </div>
      {searching ? (
        results.length === 0 ? (
          <div className={styles.empty}>
            <p className={styles.emptyTitle}>No shortcuts match “{query.trim()}”</p>
            <Button onClick={clear}>Clear search</Button>
          </div>
        ) : (
          <OverlayScroll wrapperClassName={styles.scroll} className={styles.results} role="region" aria-label="Matching shortcuts" tabIndex={0}>
            {results.map((g) => (
              <section key={g.tab}>
                <h3 className={styles.resultTitle}>{g.tab}</h3>
                <ShortcutTable rows={g.rows} caption={g.tab} />
              </section>
            ))}
          </OverlayScroll>
        )
      ) : (
        <>
          <Tabs id={baseId} label="Shortcut categories" value={tab} onChange={setTab} options={REFERENCE_TABS.map((t) => ({ value: t, label: t }))} />
          <OverlayScroll key={tab} id={`${baseId}-panel-${tab}`} role="tabpanel" aria-labelledby={`${baseId}-tab-${tab}`} wrapperClassName={styles.scroll} className={styles.results} tabIndex={0}>
            <ShortcutTable rows={referenceRows(tab)} caption={tab} />
          </OverlayScroll>
        </>
      )}
    </>
  );
}

function ShortcutTable({ rows, caption }: { rows: Shortcut[]; caption: string }) {
  return (
    <table className={styles.table}>
      <caption className="visually-hidden">{caption} shortcuts</caption>
      <colgroup>
        <col />
        <col className={styles.colKey} />
        <col className={styles.colAlt} />
      </colgroup>
      <thead className="visually-hidden">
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
            <td>{s.keys[0] && <kbd className={styles.kbd}>{spacedKey(s.keys[0])}</kbd>}</td>
            <td className={styles.alternate}>{s.keys[1] ? spacedKey(s.keys[1]) : ""}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
