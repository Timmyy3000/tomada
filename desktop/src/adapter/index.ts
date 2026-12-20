import { createContext, useContext } from "react";
import type { TomadaClient } from "./client";
import { FixtureClient } from "./fixtureClient";
import { measure } from "../app/perf";

export type { TomadaClient } from "./client";

/** The demo client: sample projects, nothing saved. Used in the browser build and in tests. */
export function createClient(): TomadaClient {
  return new FixtureClient();
}

/**
 * The client the app runs with: the local engine inside the desktop app,
 * the demo client in a plain browser. Rejects when the engine can't start.
 */
export async function startClient(isDesktop: () => boolean = desktopRuntime): Promise<TomadaClient> {
  if (!isDesktop()) return createClient();
  return measure("startup.engine", async () => {
    const { startDesktopEngine } = await import("./desktop");
    return startDesktopEngine();
  });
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
