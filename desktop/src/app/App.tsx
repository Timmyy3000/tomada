import { useEffect, useLayoutEffect, useState } from "react";
import { ClientContext, type TomadaClient } from "../adapter";
import { createEditorStore, StoreContext, useEditor, type EditorState } from "../state/store";
import { Home } from "../features/home/Home";
import { EditorShell } from "./EditorShell";
import { SettingsHost } from "../features/settings/SettingsDialog";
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
        <Screen />
        <EngineStopped />
        <SettingsHost />
      </StoreContext.Provider>
    </ClientContext.Provider>
  );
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
