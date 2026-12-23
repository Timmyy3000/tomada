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

  it("turns the sound of a track white that was made louder, also when its turn is pointed at", async () => {
    const { agent } = await setup();
    await agent((seq) => void (seq.tracks.find((t) => t.id === "t-a2")!.gainDb = 3));
    expect(line()).toHaveTextContent(/^Claude made “.+” 3 dB louder/);
    expect(lit("c-music")).toHaveAttribute("data-agent-lit", "level");
    act(() => void vi.advanceTimersByTime(LIT_MS));
    act(() => lightSteps([1]));
    expect(lit("c-music")).toHaveAttribute("data-agent-lit", "level");
  });

  it("shows all of a piece again that was added in one step and animated in the next", async () => {
    const { agent } = await setup();
    await agent((seq) => void seq.clips.push({ ...seq.clips.find((c) => c.id === "c-title")!, id: "new", start: 200 }));
    await agent((seq) => void (seq.clips.find((c) => c.id === "new")!.keyframes = [{ property: "scale", keys: [{ at: 0, value: 90, ease: "linear" }, { at: 20, value: 100, ease: "linear" }] }]));
    const kinds = () => [...document.querySelectorAll<HTMLElement>('[data-clip-id="new"] [data-agent-lit]')].map((el) => el.dataset.agentLit);
    expect(kinds()).toEqual(["key", "key"]);
    act(() => void vi.advanceTimersByTime(LIT_MS));
    act(() => lightSteps([1, 2]));
    expect(kinds()).toEqual(["all"]);
    act(() => void vi.advanceTimersByTime(QUIET_MS));
    fireEvent.click(screen.getByRole("button", { name: "Show them" }));
    expect(kinds()).toEqual(["all"]);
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

  describe("Follow", () => {
    /** Followed, with the timeline zoomed in: whether the view goes along with the next change, far from where it is. */
    async function followed() {
      const { store, agent } = await setup();
      const scroller = screen.getByTestId("timeline-scroller");
      Object.defineProperties(scroller, { clientWidth: { configurable: true, value: 600 }, clientHeight: { configurable: true, value: 300 } });
      act(() => store.getState().setZoom(16));
      act(() => void vi.advanceTimersByTime(5000));
      await agent(move("c-title", 15));
      fireEvent.click(screen.getByRole("button", { name: "Follow" }));
      const goes = async () => {
        scroller.scrollLeft = 0;
        await agent(move("c-still", 15));
        return scroller.scrollLeft > 0;
      };
      return { scroller, goes };
    }

    it("waits after a scroll, by the wheel or the scrollbar beside the timeline, and ends with the line", async () => {
      const { scroller, goes } = await followed();
      expect(await goes()).toBe(true);
      for (const look of [() => fireEvent.wheel(scroller), () => fireEvent.pointerUp(scroller.parentElement!.querySelector('[data-axis="x"]')!)]) {
        look();
        expect(await goes()).toBe(false);
        act(() => void vi.advanceTimersByTime(5000));
      }
      act(() => void vi.advanceTimersByTime(QUIET_MS));
      fireEvent.click(screen.getByRole("button", { name: "Close" }));
      expect(await goes()).toBe(false);
    });

    it("waits while the person types, not for a field that only has the focus", async () => {
      const { goes } = await followed();
      // It stays in the message box while the agent works on what was sent.
      const field = document.body.appendChild(document.createElement("input"));
      field.focus();
      expect(await goes()).toBe(true);
      fireEvent.input(field, { target: { value: "a" } });
      expect(await goes()).toBe(false);
      act(() => void vi.advanceTimersByTime(5000));
      field.type = "range";
      fireEvent.input(field, { target: { value: "20" } });
      expect(await goes()).toBe(true);
      field.remove();
    });
  });

  describe("while the film plays", () => {
    const later = () => act(() => void vi.advanceTimersByTime(600));
    async function playing() {
      const all = await setup();
      act(() => all.store.setState({ playing: true }));
      return all;
    }

    it("shows the film first, and what changed after it, without anything that moves or an outline", async () => {
      const { store, agent, first } = await playing();
      const was = first.start;
      // The page is busy: nothing is worked out until it has a moment.
      const idle: (() => void)[] = [];
      vi.stubGlobal("requestIdleCallback", (f: () => void) => idle.push(f));
      await agent(move(first.id, 30));
      vi.unstubAllGlobals();
      expect(store.getState().project!.sequence.clips.find((c) => c.id === first.id)!.start).toBe(was + 30);
      expect(line()).toBeNull();
      expect(idle).toHaveLength(1);
      act(() => idle[0]!());
      expect(line()).toHaveTextContent("Claude moved");
      expect(lit(first.id)).toBeInTheDocument();
      expect(traces()).toHaveLength(0);
      // The style sheet stops every animation of it by this.
      expect(line()!.closest("[data-film-plays]")).not.toBeNull();
      act(() => store.setState({ playing: false }));
      expect(line()!.closest("[data-film-plays]")).toBeNull();
    });

    it("shows many at once as one stretch on their row, and each of them when asked for again", async () => {
      const { agent } = await playing();
      await agent((seq) => void seq.clips.push(...Array.from({ length: 30 }, (_, i) => ({ ...seq.clips.find((c) => c.id === "c-title")!, id: `n${i}`, start: 1000 + i * 10, duration: 8 }))));
      later();
      const shown = [...document.querySelectorAll<HTMLElement>("[data-agent-lit]")];
      expect(shown.map((el) => el.dataset.agentLit)).toEqual(["stretch"]);
      // Only on the row they are on: nothing else changed.
      const row = document.querySelector('[data-clip-id="n0"]')!.closest<HTMLElement>("[data-track-id]")!;
      expect([shown[0]!.style.top, shown[0]!.style.height]).toEqual([row.style.top, row.style.height]);
      act(() => void vi.advanceTimersByTime(LIT_MS));
      expect(document.querySelector("[data-agent-lit]")).toBeNull();
      act(() => void vi.advanceTimersByTime(QUIET_MS));
      fireEvent.click(screen.getByRole("button", { name: "Show it" }));
      expect(document.querySelectorAll("[data-agent-lit]")).toHaveLength(30);
    });

    it("shows nothing of what the person has edited since, but keeps it for its turn", async () => {
      const { store, agent, first } = await playing();
      const idle: (() => void)[] = [];
      vi.stubGlobal("requestIdleCallback", (f: () => void) => idle.push(f));
      await agent(move(first.id, 30));
      await act(async () => void (await store.getState().edit({ type: "track", trackId: "t-a2", patch: { locked: true } }, "Locked", "Lock")));
      vi.unstubAllGlobals();
      act(() => idle[0]!());
      expect(line()).toBeNull();
      expect(document.querySelector("[data-agent-lit]")).toBeNull();
      act(() => lightSteps([1]));
      expect(lit(first.id)).toBeInTheDocument();
    });
  });

  it("draws one stretch for keys by the hundred", async () => {
    const { agent } = await setup();
    await agent((seq) => void (seq.clips.find((c) => c.id === "c-still")!.keyframes = [{ property: "scale", keys: Array.from({ length: 200 }, (_, at) => ({ at: at / 2, value: at, ease: "linear" as const })) }]));
    expect([...document.querySelectorAll<HTMLElement>("[data-agent-lit]")].map((el) => el.dataset.agentLit)).toEqual(["over"]);
  });
});
