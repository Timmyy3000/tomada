import { useEffect, useLayoutEffect, useState } from "react";
import { ClientContext, type TomadaClient } from "../adapter";
import { createEditorStore, StoreContext, useEditor, useEditorApi, type EditorState } from "../state/store";
import { Home } from "../features/home/Home";
import { EditorShell } from "./EditorShell";
import { copyReport, isReportShortcut } from "./perf";

export function App({ client, initial }: { client: TomadaClient; initial?: Partial<EditorState> }) {
  const [store] = useState(() => createEditorStore(client, initial));
  return (
    <ClientContext.Provider value={client}>
      <StoreContext.Provider value={store}>
        <ThemeSync />
        <Screen />
      </StoreContext.Provider>
    </ClientContext.Provider>
  );
}

/** Mirrors the theme onto <html>. A layout effect, so a flushSync commit inside a view transition applies it at once. */
export function ThemeSync() {
  const theme = useEditor((s) => s.theme);
  useLayoutEffect(() => {
    const root = document.documentElement;
    if (theme === "system") root.removeAttribute("data-theme");
    else root.setAttribute("data-theme", theme);
  }, [theme]);
  return null;
}

function Screen() {
  const screen = useEditor((s) => s.screen);
  const loadHome = useEditor((s) => s.loadHome);
  useEffect(() => {
    void loadHome();
  }, [loadHome]);
  usePerfShortcut();
  return screen === "home" ? <Home /> : <EditorShell />;
}

/** Ctrl+Alt+Shift+P anywhere copies the performance report (Settings on Home has the same item). */
function usePerfShortcut() {
  const api = useEditorApi();
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!isReportShortcut(e)) return;
      e.preventDefault();
      void copyReport().then((ok) =>
        api.setState({ toast: { id: Date.now(), text: ok ? "Performance report copied." : "Couldn't copy the performance report.", undoable: false } }),
      );
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [api]);
}
