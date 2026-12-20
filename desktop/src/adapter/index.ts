import { createContext, useContext } from "react";
import type { TomadaClient } from "./client";
import { FixtureClient } from "./fixtureClient";

export type { TomadaClient } from "./client";

/** Swap point for the engine-backed client once the SDK exists. */
export function createClient(): TomadaClient {
  return new FixtureClient();
}

export const ClientContext = createContext<TomadaClient | null>(null);

export function useClient(): TomadaClient {
  const c = useContext(ClientContext);
  if (!c) throw new Error("ClientContext missing");
  return c;
}
