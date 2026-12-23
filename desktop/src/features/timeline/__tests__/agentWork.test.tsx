import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Project, Sequence } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { LIT_MS, QUIET_MS, shortName, TRACE_MS, useAgentWork } from "../agentWork";
import { Timeline } from "../Timeline";

const lit = (id: string) => document.querySelector(`[data-clip-id="${id}"] [data-agent-lit]`);
const line = () => document.querySelector("[data-agent-line]");
const traces = () => document.querySelectorAll("[data-agent-trace]");

async function setup(by: string | undefined = "claude-code") {
  const client = new FixtureClient();
  const project = () => (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
  Object.assign(client, { changedElsewhere: async () => true, changedBy: () => by });
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
  /** Another client's edit, as the app comes to know of it. */
  const agent = (change: (seq: Sequence) => void) =>
    act(async () => {
      const p = project();
      p.sequence = structuredClone(p.sequence);
      change(p.sequence);
      await store.getState().syncExternal();
    });
  const first = store.getState().project!.sequence.clips.find((c) => !c.linkId && !c.text)!;
  return { store, agent, first };
}
const move = (id: string, by: number) => (seq: Sequence) => void (seq.clips.find((c) => c.id === id)!.start += by);

describe("an agent at work on the timeline", () => {
  beforeEach(() => void vi.useFakeTimers({ shouldAdvanceTime: true }));
  afterEach(() => {
    vi.useRealTimers();
    useAgentWork.setState({ following: false });
  });

  it("lights up what it changed, outlines where that was, says so, and cools down", async () => {
    const { agent, first } = await setup();
    expect(line()).toBeNull();
    await agent(move(first.id, 30));
    expect(lit(first.id)).toBeInTheDocument();
    expect(document.querySelectorAll("[data-agent-lit]")).toHaveLength(1);
    expect(traces()).toHaveLength(1);
    expect(line()).toHaveTextContent(/^Claude moved “.+” 1 s later/);
    act(() => void vi.advanceTimersByTime(TRACE_MS));
    expect(traces()).toHaveLength(0);
    act(() => void vi.advanceTimersByTime(LIT_MS - TRACE_MS));
    expect(lit(first.id)).toBeNull();
    expect(line()).toHaveTextContent("Claude moved");
  });

  it("sums up when it has been quiet, shows it all again, and is closed", async () => {
    const { agent, first } = await setup("codex-mcp-client");
    await agent(move(first.id, 30));
    await agent(move(first.id, 30));
    act(() => void vi.advanceTimersByTime(QUIET_MS));
    expect(line()).toHaveTextContent("Codex made 2 changesjust now");
    expect(lit(first.id)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show them" }));
    expect(lit(first.id)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(line()).toBeNull();
    expect(lit(first.id)).toBeNull();
  });

  it("lists the last steps, and goes to one", async () => {
    const { store, agent, first } = await setup();
    await agent(move(first.id, 30));
    await agent((seq) => void (seq.clips = seq.clips.filter((c) => c.id !== first.id)));
    fireEvent.click(document.querySelector("[data-agent-line] [data-popover-trigger]")!);
    const steps = screen.getByRole("dialog", { name: "Last steps" }).querySelectorAll("button");
    expect([...steps].slice(0, 2).map((b) => b.textContent)).toEqual([expect.stringMatching(/^Took out “/), expect.stringMatching(/^Moved “.+” 1 s later/)]);
    fireEvent.click(steps[1]!);
    expect(store.getState().frame).toBe(first.start + 30);
    expect(screen.queryByRole("dialog", { name: "Last steps" })).toBeNull();
  });

  it("ends with the person's next edit, and never shows for one", async () => {
    const { store, agent, first } = await setup();
    await agent(move(first.id, 30));
    expect(line()).not.toBeNull();
    await act(async () => void (await store.getState().edit({ type: "track", trackId: first.trackId, patch: { locked: true } }, "Locked", "Lock")));
    expect(line()).toBeNull();
    expect(lit(first.id)).toBeNull();
  });

  it("says nothing of the person's own work in a second window, or of what changed nothing", async () => {
    const { agent, first } = await setup("tomada-desktop");
    await agent(move(first.id, 30));
    expect(line()).toBeNull();
    const other = await setup();
    await other.agent(() => {});
    expect(line()).toBeNull();
  });

  it("points to work out of view with a tab at the edge, and goes there: always, when it is followed", async () => {
    const { store, agent } = await setup();
    const scroller = screen.getByTestId("timeline-scroller");
    Object.defineProperties(scroller, { clientWidth: { configurable: true, value: 600 }, clientHeight: { configurable: true, value: 300 } });
    act(() => store.getState().setZoom(16));
    const late = store.getState().project!.sequence.clips.find((c) => c.id === "c-still")!;
    await agent(move(late.id, 30));
    const tab = screen.getByRole("button", { name: "Go to where Claude works, 0:27" });
    fireEvent.click(tab);
    expect(scroller.scrollLeft).toBeGreaterThan(1000);
    fireEvent.scroll(scroller);
    expect(screen.queryByRole("button", { name: /^Go to where/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Follow" }));
    await agent((seq) => void (seq.clips.find((c) => c.id === "c-title")!.start += 15));
    expect(scroller.scrollLeft).toBeLessThan(600);
  });

  it("outlines what is gone, with its name, until that has faded", async () => {
    const { agent } = await setup();
    await agent((seq) => void (seq.clips = seq.clips.filter((c) => c.id !== "c-still")));
    expect(traces()).toHaveLength(1);
    expect(traces()[0]).toHaveTextContent(/\.(jpg|png)$/);
  });

  it("draws no outline over a piece that has come to its place", async () => {
    const { store, agent } = await setup();
    const at = store.getState().project!.sequence.clips.find((c) => c.id === "c-still")!;
    // As a row that goes and leaves another in its place: a piece the agent didn't touch, where the outline would be.
    await agent((seq) => void (seq.clips = seq.clips.filter((c) => c.id !== at.id)));
    const [was] = [...useAgentWork.getState().traces];
    act(() => useAgentWork.setState({ traces: [{ ...was!, key: "again", start: 12 * 30, end: 14 * 30 }] }));
    expect(traces()).toHaveLength(0);
  });

  it("calls an agent what people call it", () => {
    expect(["tomada-desktop-agent-claude", "codex-mcp-client", "hermes", "tomada-desktop-agent", undefined].map(shortName)).toEqual(["Claude", "Codex", "hermes", "An agent", "An agent"]);
  });
});
