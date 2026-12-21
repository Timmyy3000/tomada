import { createContext, useContext } from "react";
import type { TomadaClient } from "./client";
import { FixtureClient } from "./fixtureClient";
import { demoAgentTurn } from "./fixtures";

export type { TomadaClient } from "./client";

/** The demo client: sample projects, nothing saved. Used in the browser build and in tests. */
export function createClient(): TomadaClient {
  // VITE_TOMADA_DEMO_AGENT=scripted plays a scripted agent turn for every request, for screenshots of the Agent panel.
  const scripted = (import.meta.env as Record<string, string | undefined>).VITE_TOMADA_DEMO_AGENT === "scripted";
  return new FixtureClient(scripted ? { agentTurn: demoAgentTurn() } : {});
}

/**
 * The client the app runs with: the local engine inside the desktop app,
 * the demo client in a plain browser. Rejects when the engine can't start.
 */
export async function startClient(isDesktop: () => boolean = desktopRuntime): Promise<TomadaClient> {
  if (!isDesktop()) return createClient();
  const { startDesktopEngine } = await import("./desktop");
  return startDesktopEngine();
}

function desktopRuntime(): boolean {
  return (globalThis as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ !== undefined;
}

export const ClientContext = createContext<TomadaClient | null>(null);

export function useClient(): TomadaClient {
  const c = useContext(ClientContext);
  if (!c) throw new Error("ClientContext missing");
  return c;
}
