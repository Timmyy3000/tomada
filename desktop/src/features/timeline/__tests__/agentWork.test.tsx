import { act, createEvent, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Project, Sequence } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import type { BroughtStep } from "../../../adapter/client";
import { lightSteps, LIT_MS, QUIET_MS, shortName, TRACE_MS, useAgentWork } from "../agentWork";
import { Timeline } from "../Timeline";

const lit = (id: string) => document.querySelector(`[data-clip-id="${id}"] [data-agent-lit]`);
const line = () => document.querySelector("[data-agent-line]");
const traces = () => document.querySelectorAll("[data-agent-trace]");

/** The next step's maker, or several; null when that isn't known. */
let makers: (string | null)[] = [];

async function setup(by: string | null = "claude-code") {
  let revision = 0;
  let brought: BroughtStep[] | undefined;
  const client = new FixtureClient();
  const project = () => (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
  Object.assign(client, { changedElsewhere: async () => true, broughtBy: () => brought });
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
      const of = makers.length ? makers : [by];
      brought = of.includes(null) ? undefined : of.map((author) => ({ revision: ++revision, author: author! }));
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
    makers = [];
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
    act(() => void vi.advanceTimersByTime(5000));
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
    expect(["tomada-desktop-agent-claude", "codex-mcp-client", "hermes", "tomada-desktop-agent"].map(shortName)).toEqual(["Claude", "Codex", "hermes", "An agent"]);
  });

  it("names nobody when several made it, or that isn't known", async () => {
    const { agent, first } = await setup();
    makers = ["claude-code", "tomada-desktop"];
    await agent(move(first.id, 30));
    expect(line()).toHaveTextContent(/^Several changes: moved “/);
    makers = [null];
    await agent(move(first.id, 30));
    expect(line()).toHaveTextContent(/^Changed elsewhere: moved “/);
    // The same agent under two names is one.
    makers = ["claude-code", "tomada-desktop-agent-claude"];
    await agent(move(first.id, 30));
    expect(line()).toHaveTextContent(/^Claude moved “/);
    // The person went on in their second window: what the agent did is no longer the newest.
    makers = ["tomada-desktop"];
    await agent(move(first.id, 30));
    expect(line()).toBeNull();
  });

  it("shows the film as it is now even when what changed can't be shown", async () => {
    const { store, agent, first } = await setup();
    await agent(move(first.id, 30));
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const look = vi.spyOn(document, "querySelectorAll").mockImplementation(() => {
      throw new Error("no");
    });
    await agent(move(first.id, 30));
    look.mockRestore();
    expect(warn).toHaveBeenCalledWith(expect.stringContaining("could not be shown"), expect.any(Error));
    warn.mockRestore();
    expect(store.getState().project!.sequence.clips.find((c) => c.id === first.id)!.start).toBe(first.start + 60);
    expect(line()).toBeNull();
    expect(document.querySelector("[data-agent-lit]")).toBeNull();
  });

  it("lights up a turn's own steps, not the person's or another agent's", async () => {
    const { store, agent, first } = await setup();
    await agent(move("c-still", 15)); // 1, the turn's
    await act(async () => void (await store.getState().edit({ type: "move", clipIds: [first.id], delta: 3 } as never, "Moved", "Move")));
    makers = ["codex-mcp-client"];
    await agent(move("c-title", 15)); // 2, another's
    act(() => void vi.advanceTimersByTime(LIT_MS));
    act(() => lightSteps([1]));
    expect([...document.querySelectorAll("[data-agent-lit]")].map((el) => el.closest<HTMLElement>("[data-clip-id]")!.dataset.clipId)).toEqual(["c-still"]);
  });

  it("ends with undo, redo, going back and another project", async () => {
    const { store, agent, first } = await setup();
    const s = store.getState;
    await act(async () => void (await s().edit({ type: "track", trackId: first.trackId, patch: { locked: true } }, "Locked", "Lock")));
    for (const act_ of [() => s().undo(), () => s().redo(), () => s().goTo(0, "the start")]) {
      await agent((seq) => void (seq.clips.find((c) => c.id === "c-music")!.start += 30));
      expect(line()).not.toBeNull();
      await act(async () => void (await act_()));
      expect(line()).toBeNull();
    }
    await agent((seq) => void (seq.clips.find((c) => c.id === "c-music")!.start += 30));
    fireEvent.click(screen.getByRole("button", { name: "Follow" }));
    await act(async () => void store.setState({ project: { ...s().project!, id: "another" } }));
    expect(line()).toBeNull();
    expect(useAgentWork.getState().following).toBe(false);
  });

  describe("its list", () => {
    const what = () => document.querySelector<HTMLElement>("[data-agent-line] [data-popover-trigger]")!;
    const list = () => screen.queryByRole("dialog", { name: "Last steps" });
    const point = (movementX: number) => {
      const e = createEvent.pointerMove(what());
      Object.defineProperties(e, { movementX: { value: movementX }, movementY: { value: 0 }, pointerType: { value: "mouse" } });
      fireEvent(what(), e);
      act(() => void vi.advanceTimersByTime(300));
    };

    it("opens when pointed at, stays when pressed, and not for a pointer that rests", async () => {
      const { agent, first } = await setup();
      await agent(move(first.id, 30));
      point(0);
      expect(list()).toBeNull();
      point(2);
      expect(list()).not.toBeNull();
      fireEvent.click(what());
      expect(list()).not.toBeNull();
      fireEvent.click(what());
      expect(list()).toBeNull();
    });

    it("leaves Escape and the focus to the field someone types in", async () => {
      const { agent, first } = await setup();
      const field = document.body.appendChild(document.createElement("input"));
      const cancel = vi.fn();
      field.addEventListener("keydown", cancel);
      await agent(move(first.id, 30));
      field.focus();
      point(2);
      fireEvent.keyDown(field, { key: "Escape" });
      expect(cancel).toHaveBeenCalledTimes(1);
      expect(field).toHaveFocus();
      expect(list()).toBeNull();
      field.remove();
    });
  });

  it("follows only while the person isn't looking around or typing, and no more once the line is closed", async () => {
    const { store, agent } = await setup();
    const scroller = screen.getByTestId("timeline-scroller");
    Object.defineProperties(scroller, { clientWidth: { configurable: true, value: 600 }, clientHeight: { configurable: true, value: 300 } });
    act(() => store.getState().setZoom(16));
    act(() => void vi.advanceTimersByTime(5000));
    const step = (id: string) => agent(move(id, 15));
    await step("c-title");
    fireEvent.click(screen.getByRole("button", { name: "Follow" }));
    const away = async (id: string) => {
      scroller.scrollLeft = 0;
      await step(id);
      return scroller.scrollLeft > 0;
    };
    expect(await away("c-still")).toBe(true);
    fireEvent.wheel(scroller);
    expect(await away("c-still")).toBe(false);
    act(() => void vi.advanceTimersByTime(5000));
    const field = document.body.appendChild(document.createElement("input"));
    field.focus();
    expect(await away("c-still")).toBe(false);
    field.type = "range";
    expect(await away("c-still")).toBe(true);
    field.remove();
    act(() => void vi.advanceTimersByTime(QUIET_MS));
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(await away("c-still")).toBe(false);
  });

  it("draws one stretch for keys by the hundred", async () => {
    const { agent } = await setup();
    await agent((seq) => void (seq.clips.find((c) => c.id === "c-still")!.keyframes = [{ property: "scale", keys: Array.from({ length: 200 }, (_, at) => ({ at: at / 2, value: at, ease: "linear" as const })) }]));
    expect([...document.querySelectorAll<HTMLElement>("[data-agent-lit]")].map((el) => el.dataset.agentLit)).toEqual(["over"]);
  });
});
