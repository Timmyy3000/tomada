import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";
import { addRules, answerFolder, useChatRights } from "../../../adapter/chatRights";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { AgentActivity } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { AgentTurn } from "../AgentTurn";
import { AccessButton, AccessSettings } from "../ChatAccess";

beforeEach(() => {
  localStorage.clear();
  useChatRights.setState({ access: "ask", told: false, folders: {}, taken: 0 });
});
const kept = () => JSON.parse(localStorage.getItem("tomada.chatRights") ?? "null");

it("asks first until the person chose otherwise, and says once what full access means", async () => {
  const user = userEvent.setup();
  render(<AccessButton />);
  const open = async () => user.click(screen.getByRole("button", { name: /^Access: / }));
  await open();
  expect(screen.getByRole("menuitemradio", { name: /^Ask first/ })).toBeChecked();
  await user.click(screen.getByRole("menuitemradio", { name: /^Full access/ }));
  // Not yet: first what it means, with the harmless answer in hand.
  expect(useChatRights.getState().access).toBe("ask");
  expect(screen.getByRole("group", { name: "Give the chat full access" })).toHaveTextContent(/runs commands, changes and deletes files anywhere on your computer, and goes online, without asking you/);
  expect(screen.getByRole("button", { name: "Keep asking" })).toHaveFocus();
  await user.click(screen.getByRole("button", { name: "Keep asking" }));
  expect(useChatRights.getState()).toMatchObject({ access: "ask", told: false });
  await user.click(screen.getByRole("menuitemradio", { name: /^Full access/ }));
  await user.click(screen.getByRole("button", { name: "Give full access" }));
  expect(kept()).toMatchObject({ access: "full", told: true });
  expect(screen.getByRole("button", { name: "Access: Full access" })).toBeInTheDocument();
  // Back and forth from then on without a word.
  await open();
  await user.click(screen.getByRole("menuitemradio", { name: /^Ask first/ }));
  await open();
  await user.click(screen.getByRole("menuitemradio", { name: /^Full access/ }));
  expect(useChatRights.getState().access).toBe("full");
});

it("lists what it no longer asks about by folder, and takes each back", async () => {
  const user = userEvent.setup();
  addRules("C:\\Films\\Sea", ["WebSearch", "Bash(git status)"]);
  answerFolder("C:\\Films\\Sea", "m", true);
  answerFolder("C:\\Films\\Other", "m", false);
  render(
    <StoreContext.Provider value={createEditorStore(new FixtureClient({}))}>
      <AccessSettings />
    </StoreContext.Provider>,
  );
  const sea = screen.getByRole("list", { name: "Films › Sea" });
  expect(within(sea).getAllByRole("listitem").map((l) => l.textContent)).toEqual(["Uses what this folder brings for the chat", "WebSearch", "Bash(git status)"]);
  await user.click(screen.getByRole("button", { name: "Ask again: WebSearch" }));
  await user.click(screen.getByRole("button", { name: "Ask again: Uses what this folder brings for the chat" }));
  await user.click(screen.getByRole("button", { name: "Ask again: Leaves out what this folder brings for the chat" }));
  expect(kept().folders).toEqual({ "C:\\Films\\Sea": { rules: ["Bash(git status)"] } });
  // Sessions that have the old answers are opened anew.
  expect(useChatRights.getState().taken).toBe(3);
});

it("offers what the program can stop asking for, and names it; a folder has its own words", async () => {
  const user = userEvent.setup();
  const store = createEditorStore(new FixtureClient({}));
  const said: unknown[] = [];
  store.setState({ answerAgent: (id, reply) => void said.push([id, reply]) });
  const asks: AgentActivity["asks"] = [
    { id: "a", title: "Run a command", detail: "curl x.org", more: { for: "always", what: "commands that begin with curl" } },
    { id: "b", title: "Write outside this project", more: { for: "chat", what: "everything in C:/other" } },
    { id: "c", title: "Go on", answer: "always", more: { for: "chat", what: "x" } },
    { id: "f", title: "Use what this folder brings for the chat", detail: ".mcp.json", folder: true },
  ];
  render(
    <StoreContext.Provider value={store}>
      <AgentTurn message={{ id: "m", role: "agent", text: "", at: Date.now(), references: [], activity: { status: "working", steps: [], asks, edits: 0 } }} />
    </StoreContext.Provider>,
  );
  const of = (name: string) => within(screen.getByRole("group", { name }));
  const buttons = (name: string) => of(name).queryAllByRole("button").map((b) => b.textContent);
  expect(buttons("Run a command")).toEqual(["Allow", "Always allow", "Don’t allow"]);
  expect(of("Run a command").getByRole("button", { name: "Always allow" })).toHaveAccessibleDescription("Always allow is for commands that begin with curl.");
  expect(buttons("Write outside this project")).toEqual(["Allow", "Allow in this chat", "Don’t allow"]);
  expect(buttons("Use what this folder brings for the chat")).toEqual(["Use it", "Leave it out"]);
  expect(screen.getByRole("group", { name: "Go on" })).toHaveTextContent("Allowed in this chat");
  await user.click(of("Run a command").getByRole("button", { name: "Always allow" }));
  await user.click(of("Use what this folder brings for the chat").getByRole("button", { name: "Leave it out" }));
  expect(said).toEqual([["a", "always"], ["f", "no"]]);
});

it("offers Codex's own sandbox where Codex asks before every command, and says how that went", async () => {
  const user = userEvent.setup();
  const answers = [{ state: "needed" as const }, { state: "failed" as const, error: "You said no." }, { state: "ready" as const }];
  let go = () => {};
  const codexSandbox = vi.fn(async (_id: string, setUp: boolean) => {
    if (setUp) await new Promise<void>((r) => (go = r));
    return answers.shift()!;
  });
  const store = createEditorStore(Object.assign(new FixtureClient({}), { codexSandbox }));
  await store.getState().openProject("p-walkthrough");
  const show = (modelId: string, title = "Run a command") => {
    store.setState({ modelId });
    return render(
      <StoreContext.Provider value={store}>
        <AgentTurn message={{ id: "m", role: "agent", text: "", at: Date.now(), references: [], activity: { status: "working", steps: [], asks: [{ id: "a", title }], edits: 0 } }} />
      </StoreContext.Provider>,
    );
  };
  const offer = () => screen.queryByRole("group", { name: "Codex’s sandbox" });
  // Claude Code has no such thing, and Codex only for commands.
  show("claude:default").unmount();
  show("codex:default", "Write outside this project").unmount();
  expect(codexSandbox).not.toHaveBeenCalled();
  show("codex:default");
  await vi.waitFor(() => expect(offer()).toHaveTextContent(/adds two Windows accounts in which its commands run shut in, and Windows asks you to allow that/));
  await user.click(screen.getByRole("button", { name: "Set up Codex’s sandbox" }));
  expect(screen.getByRole("button", { name: "Setting it up…" })).toBeDisabled();
  await act(async () => go());
  expect(screen.getByRole("alert")).toHaveTextContent("That didn’t work. You said no. You can also run codex in a terminal");
  await user.click(screen.getByRole("button", { name: "Try again" }));
  await act(async () => go());
  expect(offer()).toBeNull();
  expect(screen.getByText(/It counts from your next request on\. This question still needs your answer\./)).toBeInTheDocument();
  expect(codexSandbox.mock.calls.map((c) => c[1])).toEqual([false, true, true]);
});
