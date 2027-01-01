import { useEffect, useLayoutEffect, useState } from "react";
import { fileOf } from "../domain/versions";
import { ClientContext, type TomadaClient } from "../adapter";
import { createEditorStore, StoreContext, useEditor, useEditorApi, type EditorState } from "../state/store";
import { answerWatch, isTauri, onClosing, onProjectFromSystem, type Watch } from "../adapter/host/host";
import { Home } from "../features/home/Home";
import { EditorShell } from "./EditorShell";
import { ChatSetupHost } from "../features/chat-setup/ChatSetup";
import { HelpFromMenuBar } from "../features/help/HelpMenu";
import { SettingsHost } from "../features/settings/SettingsDialog";
import { FloatingPreview } from "../features/preview/FloatingPreview";
import { watchFilm } from "../features/preview/watch";
import { ScreenBoundary } from "./Failure";
import { EngineStopped } from "./EngineStopped";

export function App({ client, initial }: { client: TomadaClient; initial?: Partial<EditorState> }) {
  const [store] = useState(() => createEditorStore(client, initial));
  // The project shown (none on Home), for the desktop app's session record.
  useEffect(() => {
    if (!client.showing) return;
    const shownOf = (s: EditorState) => (s.screen === "editor" ? (s.project?.id ?? null) : null);
    let last = shownOf(store.getState());
    client.showing(last);
    const stop = store.subscribe((s) => {
      const now = shownOf(s);
      if (now !== last) client.showing!((last = now));
    });
    return () => {
      stop();
      client.showing!(null);
    };
  }, [client, store]);
  return (
    <ClientContext.Provider value={client}>
      <StoreContext.Provider value={store}>
        <ThemeSync />
        <ScreenBoundary>
          <Screen />
        </ScreenBoundary>
        <EngineStopped />
        <ProjectsFromSystem />
        <SavesOnClose />
        <FloatingPreview />
        <SettingsHost />
        <ChatSetupHost />
        <HelpFromMenuBar />
      </StoreContext.Provider>
    </ClientContext.Provider>
  );
}

/** The window waits a moment for what is typed and the edits under way: closing it stops the engine that saves them. */
function SavesOnClose() {
  const api = useEditorApi();
  useEffect(() => {
    let gone = false;
    let stop = () => {};
    void onClosing(async () => void (await Promise.all([api.getState().cancelFootage(true), api.getState().settle()]))).then((s) => (gone ? s() : (stop = s)));
    return () => {
      gone = true;
      stop();
    };
  }, [api]);
  return null;
}

/** Opens the project Windows hands to the app (a double-clicked .toma), once what is under way is done. */
function ProjectsFromSystem() {
  const api = useEditorApi();
  useEffect(() => {
    if (!isTauri()) return;
    const stop = new AbortController();
    const open = async (path: string, watch: Watch | null) => {
      while (api.getState().busy && !stop.signal.aborted) await new Promise((r) => setTimeout(r, 100));
      const { client, screen, project, openProject } = api.getState();
      const id = client.projectAt?.(path) ?? null;
      if (watch && !stop.signal.aborted) {
        const { shown, says } = await watchFilm(api, id, watch).catch((e: unknown) => ({ shown: false, says: `Tomada couldn’t show it. ${e instanceof Error ? e.message : String(e)}` }));
        return void answerWatch(watch.ask, shown, says).catch((e: unknown) => console.error("Answering who asked for the film failed", e));
      }
      if (stop.signal.aborted || id === null || (screen === "editor" && project && fileOf(project.id) === id)) return;
      await openProject(id);
      // Home shows why it didn't open; in the editor the project there stays, and the reason is said.
      const { homeError, screen: now, notify } = api.getState();
      if (homeError && now === "editor") notify(homeError);
    };
    // One after the other: a second one asked for meanwhile finds what the first has opened.
    let last = Promise.resolve();
    void onProjectFromSystem((path, watch) => void (last = last.then(() => open(path, watch)).catch((e: unknown) => console.error("Opening a project failed", e))), stop.signal);
    return () => stop.abort();
  }, [api]);
  return null;
}

/** Mirrors the theme onto <html>. A layout effect, so a flushSync commit inside a view transition applies it at once. */
export function ThemeSync() {
  const theme = useEditor((s) => s.theme);
  const palette = useEditor((s) => s.palette);
  useLayoutEffect(() => {
    const root = document.documentElement;
    if (theme === "system") root.removeAttribute("data-theme");
    else root.setAttribute("data-theme", theme);
  }, [theme]);
  useLayoutEffect(() => {
    const root = document.documentElement;
    if (palette === "default") root.removeAttribute("data-palette");
    else root.setAttribute("data-palette", palette);
  }, [palette]);
  return null;
}

function Screen() {
  const screen = useEditor((s) => s.screen);
  const loadHome = useEditor((s) => s.loadHome);
  useEffect(() => {
    void loadHome();
  }, [loadHome]);
  return screen === "home" ? <Home /> : <EditorShell />;
}
