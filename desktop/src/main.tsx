import { StrictMode, useEffect, useState } from "react";
import { createRoot } from "react-dom/client";
import { LucideProvider } from "lucide-react";
import "@fontsource-variable/dm-sans/opsz.css"; // the interface, in weights between the usual ones, and closer set where it is large
import "@fontsource/dm-sans/400.css"; // captions, from here to Manrope
import "@fontsource/dm-sans/500.css";
import "@fontsource/dm-sans/600.css";
import "@fontsource/dm-sans/700.css"; // Bold captions, as the engine draws them
import "@fontsource/manrope/700.css";
import "./styles/global.css";
import { App } from "./app/App";
import { createClient, startClient, type TomadaClient } from "./adapter";
import { isTauri } from "./adapter/host/host";
import { noteScreenCard } from "./adapter/host/note";
import { EngineStartError } from "./app/EngineStartError";
import { AppBoundary } from "./app/Failure";
import { installViewCommands } from "./app/layout/commands";
import { installInputModality } from "./app/inputModality";
import { isMac } from "./platform";

installViewCommands();
installInputModality();
if (isTauri()) noteScreenCard();
// For the styles: the window's buttons lie over the page there.
if (isMac && isTauri()) document.documentElement.dataset.mac = "";
// Before anything needs them: a weight first used by the editor would hold up a project's first picture.
void document.fonts?.load('450 13px "DM Sans Variable"').catch(() => {});
for (const weight of [400, 500, 600, 700]) void document.fonts?.load(`${weight} 14px "DM Sans"`).catch(() => {});

/** Start the engine (desktop) or the demo client (browser), then show the app. */
function Boot() {
  const [state, setState] = useState<{ client: TomadaClient } | { error: string } | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let live = true;
    let started: TomadaClient | null = null;
    startClient().then(
      (client) => {
        started = client;
        // Dev builds only: captures reach the client to set up states the demo has no button for.
        if (import.meta.env.DEV) (window as { __tomadaClient?: TomadaClient }).__tomadaClient = client;
        if (live) setState({ client });
        else close(client);
      },
      (e: unknown) => live && setState({ error: e instanceof Error ? e.message : String(e) }),
    );
    return () => {
      live = false;
      // StrictMode runs this effect twice in development: stop the first engine.
      if (started) close(started);
    };
  }, [attempt]);
  // Stop the engine when the window goes away.
  useEffect(() => {
    if (!state || !("client" in state)) return;
    const stop = () => close(state.client);
    window.addEventListener("pagehide", stop);
    return () => window.removeEventListener("pagehide", stop);
  }, [state]);

  if (!state) return null;
  if ("error" in state) {
    return (
      <EngineStartError
        message={state.error}
        onRetry={() => {
          setState(null);
          setAttempt((n) => n + 1);
        }}
        onDemo={() => setState({ client: createClient() })}
      />
    );
  }
  return (
    <AppBoundary>
      <App client={state.client} />
    </AppBoundary>
  );
}

function close(client: TomadaClient) {
  (client as { close?: () => void }).close?.();
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    {/* Every icon's lines are 1.8 px, whatever its size. */}
    <LucideProvider strokeWidth={1.8} nonScalingStroke>
      <Boot />
    </LucideProvider>
  </StrictMode>,
);
