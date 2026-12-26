import { act, render, waitFor, within } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";

const system = vi.hoisted(() => ({ waiting: null as { path: string; watch: unknown } | null, answers: [] as { ask: string; shown: boolean; says: string }[], listeners: new Set<() => void>() }));
vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  convertFileSrc: (p: string) => p,
  invoke: async (command: string, args?: { answer: (typeof system.answers)[number] }) => {
    if (command === "watch_answer") system.answers.push(args!.answer);
    if (command !== "take_opened_project") return null;
    const handed = system.waiting;
    system.waiting = null;
    return handed;
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: async (name: string, f: () => void) => (name === "tomada://open-project" && system.listeners.add(f), () => system.listeners.delete(f)) }));

const smallWindow = vi.hoisted(() => ({ open: vi.fn() }));
vi.mock("../../adapter/host/smallWindow", () => ({ openSmallWindow: smallWindow.open, showEditor: async () => {} }));

import { App } from "../App";
import { usePreview } from "../../features/preview/store";

it("opens the project the app was started with, and one handed over later, though effects run twice", async () => {
  const client = new FixtureClient();
  const open = vi.spyOn(client, "openProject");
  (client as { projectAt?: (p: string) => string }).projectAt = (p) => (p.includes("walkthrough") ? "p-walkthrough" : "p-missing");
  system.waiting = { path: "D:\\films\\walkthrough.toma", watch: null };
  render(
    <StrictMode>
      <App client={client} />
    </StrictMode>,
  );
  await vi.waitFor(() => expect(open).toHaveBeenCalledWith("p-walkthrough", { quick: true }));
  await vi.waitFor(() => expect(system.listeners.size).toBe(1));
  system.waiting = { path: "D:\\films\\other.toma", watch: null };
  system.listeners.forEach((f) => f());
  await vi.waitFor(() => expect(open).toHaveBeenCalledWith("p-missing", { quick: true }));
  expect(open).toHaveBeenCalledTimes(2);
});

describe("a film an agent asks to be watched", () => {
  const FILM = "D:\\films\\walkthrough.toma";
  const start = () => {
    const el = document.body.appendChild(document.createElement("iframe"));
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
    smallWindow.open.mockImplementation(async (_w: number, _h: number, closed: () => void) => ({ window: el.contentWindow!, place: async () => ({}), setPlace: async () => {}, fullScreen: () => {}, close: closed }));
    const client = new FixtureClient();
    (client as { projectAt?: (p: string) => string | null }).projectAt = (p) => (p.includes("walkthrough") ? "p-walkthrough" : p.includes("missing") ? "p-missing" : null);
    render(<App client={client} />);
    return within(el.contentWindow!.document.body);
  };
  const ask = async (path: string, watch: { ask: string; at: number | null; alone: boolean }) => {
    system.waiting = { path, watch };
    await waitFor(() => expect(system.listeners.size).toBe(1));
    act(() => system.listeners.forEach((f) => f()));
    await waitFor(() => expect(system.answers.at(-1)?.ask).toBe(watch.ask));
    return system.answers.at(-1)!;
  };
  afterEach(() => {
    act(() => usePreview.setState({ small: null, opening: false, nothing: null }));
    system.answers.length = 0;
    smallWindow.open.mockReset();
    vi.restoreAllMocks();
  });

  it("opens in the small window at the place asked for, and asked again only goes there", async () => {
    const small = start();
    expect(await ask(FILM, { ask: "1", at: 2, alone: true })).toMatchObject({ shown: true });
    const head = await small.findByRole("slider", { name: "Playhead" });
    const second = Number((head as HTMLInputElement).value) / 2;
    expect(second).toBeGreaterThan(20);
    expect(await ask(FILM, { ask: "2", at: 4, alone: true })).toMatchObject({ shown: true });
    await waitFor(() => expect(Number((head as HTMLInputElement).value)).toBe(second * 4));
    expect(smallWindow.open).toHaveBeenCalledTimes(1);
  });

  it("leaves the film that is open alone when another is asked for", async () => {
    const small = start();
    await ask(FILM, { ask: "1", at: null, alone: true });
    const said = await ask("D:\\films\\missing.toma", { ask: "2", at: null, alone: true });
    expect(said.shown).toBe(false);
    expect(said.says).toContain("another film open, “First walkthrough”");
    expect(small.getByRole("main", { name: "First walkthrough, floating preview" })).toBeInTheDocument();
  });

  it("says in the small window why a film didn't open, when that is all there is", async () => {
    const small = start();
    expect(await ask("D:\\films\\notes.toma", { ask: "1", at: null, alone: true })).toMatchObject({ shown: false });
    expect(await small.findByText("The film didn’t open")).toBeInTheDocument();
    expect(small.getByRole("button", { name: "Open editor" })).toBeInTheDocument();
    act(() => usePreview.getState().small!.close());
    expect(await ask("D:\\films\\notes.toma", { ask: "2", at: null, alone: false })).toMatchObject({ shown: false });
    expect(smallWindow.open).toHaveBeenCalledTimes(1);
  });
});
