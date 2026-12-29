import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import type { ProviderEvent } from "../../../../agent-host/events";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { applyAgentEvent, agentReply } from "../../../domain/agent";
import { isPlaySpace } from "../../../app/spaceKey";
import { createEditorStore, StoreContext } from "../../../state/store";
import { AgentPanel } from "../AgentPanel";
import { AgentTurn } from "../AgentTurn";

beforeEach(() => localStorage.clear());

const turnOf = (events: ProviderEvent[]) => events.reduce((m, e) => applyAgentEvent(m, e), agentReply("m", Date.now()));
const show = (events: ProviderEvent[]) => {
  const store = createEditorStore(new FixtureClient({}));
  const m = turnOf(events);
  const view = render(
    <StoreContext.Provider value={store}>
      <AgentTurn message={{ ...m, activity: m.activity! }} />
    </StoreContext.Provider>,
  );
  return { store, view };
};
const t = { turnId: "t" };

it("shows a command while it runs, then each step with what it was done with and what came out", async () => {
  const user = userEvent.setup();
  const run: ProviderEvent[] = [
    { type: "tool.started", ...t, toolId: "1", name: "WebFetch", input: { url: "https://x.org/boat", prompt: "p" } },
    { type: "tool.finished", ...t, toolId: "1", ok: true, output: "A page about boats" },
    { type: "tool.started", ...t, toolId: "2", name: "web search", input: "boats" },
    { type: "tool.finished", ...t, toolId: "2", ok: true, input: "https://y.org" },
    { type: "tool.started", ...t, toolId: "3", name: "send", server: "mail", input: { to: "a" } },
    { type: "tool.finished", ...t, toolId: "3", ok: false, error: "Refused." },
    { type: "tool.started", ...t, toolId: "4", name: "edit_apply", server: "tomada", input: { ops: [], description: "x" } },
    { type: "tool.finished", ...t, toolId: "4", ok: true },
    { type: "tool.started", ...t, toolId: "5", name: "Bash", input: { command: "convert a.png b.jpg", description: "Harmless" } },
  ];
  const { view } = show(run);
  expect(screen.getByRole("status")).toHaveTextContent("Running a command");
  expect(screen.getAllByText("convert a.png b.jpg")[0]).toBeInTheDocument();
  view.unmount();

  show([...run, { type: "tool.finished", ...t, toolId: "5", ok: true, output: "done\n2 files" }, { type: "turn.done", ...t, status: "completed" }]);
  await user.click(screen.getByText("Activity"));
  const steps = screen.getAllByRole("listitem");
  expect(steps.map((s) => s.querySelector("[class*=stepName]")!.textContent)).toEqual(["Open a page", "Open a page", "Use send of mail", "Edit the timeline", "Run a command"]);
  expect(steps[0]).toHaveTextContent("https://x.org/boat");
  expect(steps[1]).toHaveTextContent("https://y.org");
  // Tomada's own steps say it by their name: nothing to open.
  expect(steps[3]!.querySelector("details")).toBeNull();
  await user.click(within(steps[4]!).getAllByText("convert a.png b.jpg")[0]!);
  expect(within(steps[4]!).getByLabelText("Result")).toHaveTextContent("done 2 files");
  expect(steps[4]).not.toHaveTextContent("Harmless");
});

it("says of a step that it wasn't allowed or was stopped, and whose words explain a command", async () => {
  const user = userEvent.setup();
  const { view } = show([{ type: "approval.needed", ...t, approvalId: "a", title: "Run a command", says: { by: "Claude", words: "Fetch the picture" }, detail: "curl x.org" }]);
  expect(screen.getByRole("group", { name: "Run a command" })).toHaveTextContent(/Run a command\s*Claude says: Fetch the picture\s*curl x\.org/);
  view.unmount();
  show([
    { type: "tool.started", ...t, toolId: "1", name: "Bash", input: { command: "rm a" } },
    { type: "tool.finished", ...t, toolId: "1", ok: false, why: "declined" },
    { type: "tool.started", ...t, toolId: "2", name: "Bash", input: { command: "ping" } },
    { type: "turn.done", ...t, status: "interrupted" },
  ]);
  await user.click(screen.getByText("Activity"));
  const [no, stopped] = screen.getAllByRole("listitem");
  expect(no).toHaveTextContent(/Not allowed.*You didn’t allow it\./);
  expect(stopped).toHaveTextContent(/Stopped.*You stopped it\./);
  expect(screen.queryByLabelText("Failed")).toBeNull();
});

it("lets the user answer its questions: one, several, or in their own words", async () => {
  const user = userEvent.setup();
  const { store } = show([
    { type: "question.needed", ...t, approvalId: "q", questions: [{ id: "a", question: "Which colour?", options: [{ label: "Red", description: "Warm" }, { label: "Blue" }] }, { id: "b", question: "Which sizes?", several: true, options: [{ label: "S" }, { label: "L" }] }, { id: "c", question: "Your code?", secret: true, options: [] }] },
  ]);
  const said = vi.fn();
  store.setState({ answerQuestions: said, answerAgent: said });
  const send = screen.getByRole("button", { name: "Answer" });
  expect(send).toBeDisabled();
  await user.click(screen.getByRole("radio", { name: "Red" }));
  // In their own words instead of one, and beside several.
  await user.type(screen.getByRole("textbox", { name: "Something else: Which colour?" }), "Green");
  expect(screen.getByRole("radio", { name: "Red" })).not.toBeChecked();
  await user.click(screen.getByRole("checkbox", { name: "S" }));
  await user.type(screen.getByRole("textbox", { name: "Something else: Which sizes?" }), "XL");
  expect(send).toBeDisabled();
  const code = screen.getByLabelText("Your code?");
  expect(code).toHaveAttribute("type", "password");
  await user.type(code, "1234");
  await user.click(send);
  expect(said).toHaveBeenCalledWith("q", { a: ["Green"], b: ["S", "XL"], c: ["1234"] });
  await user.click(screen.getByRole("button", { name: "Skip" }));
  expect(said).toHaveBeenLastCalledWith("q", "no");
  // Space chooses here, and doesn't play the film.
  const box = screen.getByRole("checkbox", { name: "L" });
  let plays: boolean | undefined;
  box.addEventListener("keydown", (e) => (plays = isPlaySpace(e)));
  box.focus();
  await user.keyboard(" ");
  expect(plays).toBe(false);
});

it("shows a turn the agent begins by itself in its own chat, and what it left running, to be stopped", async () => {
  const user = userEvent.setup();
  let say: (chatId: string, e: ProviderEvent) => void = () => {};
  const ended = vi.fn(), answered = vi.fn();
  const client = Object.assign(new FixtureClient({}), { hearAgent: (f: typeof say) => void (say = f), endForAgent: ended, answerAgent: answered });
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <AgentPanel />
    </StoreContext.Provider>,
  );
  const id = store.getState().chats[0]!.id;
  act(() => {
    say(id, { type: "background", tasks: [{ id: "b1", what: "npm run dev" }] });
    say("another", { type: "background", tasks: [{ id: "b2", what: "not here" }] });
  });
  const list = screen.getByRole("list", { name: "Still running" });
  expect(list).toHaveTextContent("npm run dev");
  await user.click(screen.getByRole("button", { name: "Stop npm run dev" }));
  expect(ended).toHaveBeenCalledWith(id, "b1");
  act(() => {
    say(id, { type: "background", tasks: [] });
    say(id, { type: "turn.started", turnId: "t2", own: true });
    say(id, { type: "text.delta", turnId: "t2", text: "The server " });
    say(id, { type: "question.needed", turnId: "t2", approvalId: "q", questions: [{ id: "a", question: "Go on?", options: [{ label: "Yes" }] }] });
  });
  expect(screen.queryByRole("list", { name: "Still running" })).toBeNull();
  expect(screen.getByText("Something it left running has ended, so it went on.")).toBeInTheDocument();
  // It counts as work: Stop is there, and no other request goes out meanwhile.
  expect(screen.getByRole("button", { name: "Stop" })).toBeInTheDocument();
  await user.click(screen.getByRole("radio", { name: "Yes" }));
  await user.click(screen.getByRole("button", { name: "Answer" }));
  expect(answered).toHaveBeenCalledWith(id, "q", { a: ["Yes"] });
  expect(screen.getByRole("group", { name: "Go on?" })).toHaveTextContent(/Answered.*Yes/);
  act(() => {
    say(id, { type: "text.delta", turnId: "t2", text: "is ready." });
    say(id, { type: "turn.done", turnId: "t2", status: "completed" });
  });
  expect(store.getState().chats[0]!.messages.at(-1)).toMatchObject({ own: true, activity: { status: "done" } });
  expect(store.getState().chats[0]!.messages.at(-1)!.text).toBe("The server is ready.");
  expect(screen.getByRole("button", { name: "Send" })).toBeInTheDocument();
});
