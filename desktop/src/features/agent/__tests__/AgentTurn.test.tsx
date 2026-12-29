import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { demoAgentTurn } from "../../../adapter/fixtures";
import { createEditorStore, StoreContext } from "../../../state/store";
import { agentReply, applyAgentEvent } from "../../../domain/agent";
import type { AgentActivity } from "../../../domain/types";
import { AgentPanel } from "../AgentPanel";
import { AgentTurn } from "../AgentTurn";

vi.setConfig({ testTimeout: 20_000 });
// jsdom draws no canvas: the orb as what it is told.
vi.mock("thinking-orbs", () => ({ ThinkingOrb: ({ state, paused }: { state: string; paused: boolean }) => <i data-testid="orb" data-state={state} data-paused={paused} /> }));
afterEach(() => vi.unstubAllGlobals());

async function setup() {
  const store = createEditorStore(new FixtureClient({ agentTurn: demoAgentTurn(), transcribeTick: 1 }));
  await store.getState().openProject("p-walkthrough");
  const user = userEvent.setup({ delay: null });
  render(
    <StoreContext.Provider value={store}>
      <AgentPanel />
    </StoreContext.Provider>,
  );
  await user.type(screen.getByRole("textbox", { name: "Request" }), "Move the demo to 00:12{Enter}");
  return { store, user };
}

describe("an agent turn in the panel", () => {
  it("streams the turn, asks before acting, and ends with what landed", async () => {
    const { user } = await setup();
    // Working: the state line, and Stop in place of Send.
    expect(screen.getByText("Thinking")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Stop" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Send" })).not.toBeInTheDocument();

    const ask = await screen.findByRole("group", { name: "Read a file outside the workspace" });
    expect(ask).toHaveTextContent("C:/Users/me/Desktop/launch-script.txt");
    expect(screen.getByText("Waiting for your answer")).toBeInTheDocument();
    await user.click(within(ask).getByRole("button", { name: "Allow" }));
    expect(ask).toHaveTextContent("Allowed");

    expect(await screen.findByText("1 edit on the timeline")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Send" })).toBeInTheDocument();
    expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(["Read the timeline", "Edit the timeline"]);
    // Progress before a tool and the answer after it are separate paragraphs.
    const first = screen.getByText("Moving the screen recording to 00:12.");
    expect(first.tagName).toBe("P");
    expect(first.nextElementSibling).toBe(screen.getByText("Moved the demo 4 seconds earlier. Captions and music are unchanged."));
  });

  it("thinks with the orb: it moves while the agent works, waits with a question, and goes with the turn", async () => {
    const { user } = await setup();
    expect(screen.getByTestId("orb")).toHaveAttribute("data-paused", "false");
    const ask = await screen.findByRole("group", { name: "Read a file outside the workspace" });
    expect(screen.getByTestId("orb")).toHaveAttribute("data-paused", "true");
    await user.click(within(ask).getByRole("button", { name: "Allow" }));
    await screen.findByText("1 edit on the timeline");
    expect(screen.queryByTestId("orb")).toBeNull();
  });

  it("keeps the orb still with fewer animations in Windows", async () => {
    vi.stubGlobal("matchMedia", (query: string) => ({ matches: query === "(prefers-reduced-motion: reduce)", media: query, addEventListener() {}, removeEventListener() {} }));
    await setup();
    expect(screen.getByTestId("orb")).toHaveAttribute("data-paused", "true");
  });

  it("answers only the running turn's question, though a new session's ids start again", async () => {
    const store = createEditorStore(new FixtureClient({ agentTurn: demoAgentTurn(), transcribeTick: 1 }));
    await store.getState().openProject("p-walkthrough");
    const asks = () => store.getState().chats[0]!.messages.flatMap((m) => m.activity?.asks ?? []);
    const waitAsk = async (n: number) => {
      while (asks().length < n) await new Promise((r) => setTimeout(r, 1));
    };
    for (const [n, reply] of [
      [1, "once"],
      [2, "no"],
    ] as const) {
      store.getState().setDraft(`request ${n}`);
      const sent = store.getState().send();
      await waitAsk(n);
      store.getState().answerAgent("a1", reply);
      await sent;
    }
    expect(asks().map((q) => [q.id, q.answer])).toEqual([
      ["a1", "allowed"],
      ["a1", "declined"],
    ]);
    // Nothing is waiting now: an answer to a1 changes nothing.
    store.getState().answerAgent("a1", "once");
    expect(asks().map((q) => q.answer)).toEqual(["allowed", "declined"]);
  });

  it("stops a turn, and leaves the question it was waiting on declined", async () => {
    const { user } = await setup();
    const ask = await screen.findByRole("group", { name: "Read a file outside the workspace" });
    await user.click(screen.getByRole("button", { name: "Stop" }));
    expect(await screen.findByText("You stopped it here.")).toBeInTheDocument();
    expect(ask).toHaveTextContent("Not allowed");
    expect(screen.queryByText("1 edit on the timeline")).not.toBeInTheDocument();
  });

  it("says what a step does in the words of the moment", () => {
    for (const [tool, says] of [["transcribe", "Listening to what is said"], ["matte_make", "Cutting out a person"], ["render_png", "Rendering a frame"]] as const) {
      const activity: AgentActivity = { status: "working", steps: [{ id: "s", tool, server: "tomada", state: "running" }], asks: [], edits: 0 };
      const { unmount } = render(
        <StoreContext.Provider value={createEditorStore(new FixtureClient({}))}>
          <AgentTurn message={{ id: "m", role: "agent", text: "", at: Date.now(), references: [], activity }} />
        </StoreContext.Provider>,
      );
      expect(screen.getByRole("status")).toHaveTextContent(says);
      unmount();
    }
  });

  it("says how far a running shot is, and no more once it is done", () => {
    const start = (toolId: string) => ({ type: "tool.started", turnId: "t", toolId, name: "shot_make", server: "tomada" }) as const;
    const far = (percent: number) => ({ type: "tool.progress", turnId: "", name: "shot_make", percent, stage: "drawing frames" }) as const;
    const store = createEditorStore(new FixtureClient());
    const at = (...events: Parameters<typeof applyAgentEvent>[1][]) => events.reduce((m, e) => applyAgentEvent(m, e), agentReply("m", 0));
    const show = (m: ReturnType<typeof at>) => (
      <StoreContext.Provider value={store}>
        <AgentTurn message={m as Parameters<typeof AgentTurn>[0]["message"]} />
      </StoreContext.Provider>
    );
    // Two at once: the engine is at the first.
    const running = at(start("a"), start("b"), far(42));
    expect(running.activity!.steps.map((s) => s.at?.percent)).toEqual([42, undefined]);
    const { rerender } = render(show(at(start("a"), far(42))));
    expect(screen.getByText("42%")).toHaveAttribute("title", "drawing frames");
    expect(screen.getByRole("status")).toHaveTextContent(/^Making a 3D shot$/);
    // Every call ends at 100, a short one too: that alone says nothing.
    const done = at(start("a"), far(42), far(100), { type: "tool.finished", turnId: "t", toolId: "a", ok: true });
    expect(done.activity!.steps).toEqual([{ id: "a", tool: "shot_make", server: "tomada", state: "done" }]);
    rerender(show(done));
    expect(screen.queryByText(/%/)).toBeNull();
    // Refused, it says why in a sentence, not in the engine's own form.
    const refused = (error: string) => at(start("a"), { type: "tool.finished", turnId: "t", toolId: "a", ok: false, error });
    rerender(show(refused('{"error":{"code":"not_found","message":"Blender is not here yet."}}')));
    expect(screen.getByText("Blender is not here yet.")).toBeInTheDocument();
    rerender(show(refused("{broken")));
    expect(screen.getByText("{broken")).toBeInTheDocument();
  });

  it("says whether ums are only looked for or taken out, and names a stretch cut out of the film", () => {
    const start = (name: string, input: unknown) => applyAgentEvent(agentReply("m", Date.now()), { type: "tool.started", turnId: "t", toolId: "s", name, server: "tomada", input });
    const out = { op: "take_out", stretches: [["1", "2"]], clips: ["talk"] };
    for (const [name, input, says] of [
      ["speech_tighten", { list: true }, "Finding ums and pauses"],
      ["speech_tighten", { list: false }, "Taking out ums and pauses"],
      ["edit_apply", { ops: [out, out] }, "Cutting out a stretch"],
      ["edit_apply", { ops: [out, { op: "remove_clip", id: "b" }] }, "Editing the timeline"],
      ["edit_apply", { ops: [] }, "Editing the timeline"],
    ] as const) {
      const message = start(name, input);
      const { unmount } = render(
        <StoreContext.Provider value={createEditorStore(new FixtureClient({}))}>
          <AgentTurn message={{ ...message, activity: message.activity! }} />
        </StoreContext.Provider>,
      );
      expect(screen.getByRole("status")).toHaveTextContent(says);
      unmount();
    }
  });

  it("offers to try again only after a turn that changed nothing, and sends the same request", async () => {
    const failed = { type: "turn.done", turnId: "t", status: "failed", error: "Lost." } as const;
    const step = (name: string) => ({ type: "tool.started", turnId: "t", toolId: name, name, server: "tomada" }) as const;
    const landed = { type: "edit.landed", turnId: "t", toolId: "e", tool: "edit_apply", revision: 2 } as const;
    const tighten = (input: object) => ({ ...step("speech_tighten"), input }) as const;
    const finished = (toolId: string) => ({ type: "tool.finished", turnId: "t", toolId, ok: true }) as const;
    for (const [did, again] of [
      [[], true],
      [[step("timeline_inspect")], true],
      [[step("guide")], true],
      [[step("transcribe")], true],
      [[step("edit_apply")], false], // cut off: it may have landed
      [[step("timeline_inspect"), landed], false],
      [[step("shell")], false],
      [[tighten({ list: true })], true],
      [[tighten({})], false], // cut off
      [[tighten({}), finished("speech_tighten")], true], // found nothing to take out
      [[tighten({}), finished("speech_tighten"), landed], false],
      [[{ ...step("edit_apply"), input: { ops: [{ op: "take_out" }] } }], false],
    ] as const) {
      const store = createEditorStore(new FixtureClient({ agentTurn: [...did, failed], transcribeTick: 1 }));
      await store.getState().openProject("p-walkthrough");
      const { unmount } = render(
        <StoreContext.Provider value={store}>
          <AgentPanel />
        </StoreContext.Provider>,
      );
      await act(async () => {
        store.getState().setDraft("Cut it");
        await store.getState().send();
      });
      expect(screen.getByRole("alert")).toHaveTextContent("Couldn’t finish. Lost.");
      const button = screen.queryByRole("button", { name: "Try again" });
      expect(button !== null).toBe(again);
      if (button) {
        await userEvent.click(button);
        expect(store.getState().chats[0]!.messages.filter((m) => m.role === "user").map((m) => m.text)).toEqual(["Cut it", "Cut it"]);
      }
      unmount();
    }
  });
});
