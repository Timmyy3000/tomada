import { render } from "@testing-library/react";
import { StrictMode } from "react";
import { expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";

const system = vi.hoisted(() => ({ waiting: null as string | null, listeners: new Set<() => void>() }));
vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  convertFileSrc: (p: string) => p,
  invoke: async (command: string) => {
    if (command !== "take_opened_project") return null;
    const path = system.waiting;
    system.waiting = null;
    return path;
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: async (name: string, f: () => void) => (name === "tomada://open-project" && system.listeners.add(f), () => system.listeners.delete(f)) }));

import { App } from "../App";

it("opens the project the app was started with, and one handed over later, though effects run twice", async () => {
  const client = new FixtureClient();
  const open = vi.spyOn(client, "openProject");
  (client as { projectAt?: (p: string) => string }).projectAt = (p) => (p.includes("walkthrough") ? "p-walkthrough" : "p-missing");
  system.waiting = "D:\\films\\walkthrough.toma";
  render(
    <StrictMode>
      <App client={client} />
    </StrictMode>,
  );
  await vi.waitFor(() => expect(open).toHaveBeenCalledWith("p-walkthrough", { quick: true }));
  await vi.waitFor(() => expect(system.listeners.size).toBe(1));
  system.waiting = "D:\\films\\other.toma";
  system.listeners.forEach((f) => f());
  await vi.waitFor(() => expect(open).toHaveBeenCalledWith("p-missing", { quick: true }));
  expect(open).toHaveBeenCalledTimes(2);
});
