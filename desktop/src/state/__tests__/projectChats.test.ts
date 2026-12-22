import type { AgentSendResult } from "../../adapter/client";
import type { ProviderEvent } from "../../adapter/agent";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { AgentConnection, AgentModel, ChatMessage, Project } from "../../domain/types";
import { createEditorStore, MODEL_KEY, PROVIDERS_KEY, selectActiveChat } from "../store";

const A = "p-walkthrough";
const B = "p-launch";
const row = (id: string, provider: string, more: Partial<AgentModel> = {}): AgentModel => ({ id, label: id, provider, efforts: ["low", "max"], defaultEffort: "low", ...more });
const LISTS = { claude: [row("claude:default", "Claude Code", { isDefault: true }), row("claude:opus", "Claude Code")], codex: [row("codex:gpt-a", "Codex", { isDefault: true }), row("codex:gpt-b", "Codex")] };

/** Both providers connected; each turn runs until the test ends it. */
class TurnClient extends FixtureClient {
  turns: { projectId: string; chatId: string; model: string; say: (e: ProviderEvent) => void; end: (e?: Partial<Extract<ProviderEvent, { type: "turn.done" }>>) => void }[] = [];
  stopped: string[] = [];
  async restartEngine() {}
  override async agentConnection(): Promise<AgentConnection> {
    return { status: "connected", models: [LISTS.claude[0]!, LISTS.codex[0]!], installed: { claude: true, codex: true } };
  }
  async agentModels(_p: string, provider: "claude" | "codex") {
    return LISTS[provider];
  }
  override sendAgentMessage(projectId: string, chatId: string, _m: ChatMessage, model: { id: string }, onEvent: (e: ProviderEvent) => void): Promise<AgentSendResult> {
    return new Promise((resolve) => {
      onEvent({ type: "turn.started", turnId: "t" });
      this.turns.push({
        projectId,
        chatId,
        model: model.id,
        say: onEvent,
        end: (e = {}) => {
          onEvent({ type: "turn.done", turnId: "t", status: "completed", ...e });
          resolve({ delivered: true });
        },
      });
    });
  }
  override stopAgent(chatId: string): void {
    this.stopped.push(chatId);
    this.turns.find((t) => t.chatId === chatId)?.end({ status: "interrupted" });
  }
}

async function setup() {
  localStorage.setItem(PROVIDERS_KEY, JSON.stringify({ claude: true, codex: true }));
  const client = new TurnClient();
  const store = createEditorStore(client);
  const s = () => store.getState();
  const open = async (id: string) => {
    s().goHome();
    await s().openProject(id);
    expect(s().project?.id).toBe(id);
    await new Promise((r) => setTimeout(r, 0));
  };
  const send = (text: string) => {
    s().setDraft(text);
    return s().send();
  };
  const chat = () => selectActiveChat(s())!;
  const said = () => chat().messages.map((m) => m.text);
  await open(A);
  return { client, store, s, open, send, chat, said };
}

beforeEach(() => localStorage.clear());

describe.each(["claude:opus", "codex:gpt-b"])("chats stay with their project while the app runs (%s)", (model) => {
  it("leave and return idle: its chats, the one open, drafts, model and effort are back, and the next send is in the same chat", async () => {
    const { client, s, open, send, chat, said } = await setup();
    s().setModel(model);
    s().setEffort("max");
    const turn = send("Cut the pause");
    client.turns[0]!.say({ type: "text.delta", turnId: "t", text: "Done." });
    client.turns[0]!.end();
    await turn;
    const first = chat().id;
    s().newChat();
    s().setDraft("half a thought");
    const second = chat().id;
    s().switchChat(first);
    s().setDraft("next");

    await open(B);
    expect(s().chats).toHaveLength(1);
    expect(chat()).toMatchObject({ messages: [], draft: "" });
    s().setModel("claude:default"); // B's own choice

    await open(A);
    expect(s().chats.map((c) => [c.id, c.draft])).toEqual([[second, "half a thought"], [first, "next"]]);
    expect(chat().id).toBe(first);
    expect(said()).toEqual(["Cut the pause", "Done."]);
    expect(s()).toMatchObject({ modelId: model, effort: "max" });
    void s().send();
    expect(client.turns[1]).toMatchObject({ projectId: A, chatId: first, model });
    client.turns[1]!.end();

    await open(B);
    expect(s().modelId).toBe("claude:default");
  });

  it("leave mid-turn, and it ends while away: its steps and result are there on return, and never in the other project", async () => {
    const { client, s, open, send, chat, said } = await setup();
    s().setModel(model);
    const turn = send("Cut the pause");
    await open(B);
    const before = structuredClone(s().chats);
    const t = client.turns[0]!;
    t.say({ type: "tool.started", turnId: "t", toolId: "x", name: "edit_apply", server: "tomada" });
    t.say({ type: "tool.finished", turnId: "t", toolId: "x", ok: true });
    t.say({ type: "edit.landed", turnId: "t", toolId: "x", tool: "edit_apply", revision: 2 });
    t.say({ type: "text.delta", turnId: "t", text: "Cut it." });
    t.end();
    await turn;
    expect(s().chats).toEqual(before);
    await open(A);
    expect(said()).toEqual(["Cut the pause", "Cut it."]);
    expect(chat().messages[1]!.activity).toMatchObject({ status: "done", edits: 1, steps: [{ tool: "edit_apply", state: "done" }] });
  });

  it("leave mid-turn and return before it ends: it is still working, goes on, and Stop reaches it", async () => {
    const { client, s, open, send, chat, said } = await setup();
    s().setModel(model);
    const turn = send("Cut the pause");
    client.turns[0]!.say({ type: "text.delta", turnId: "t", text: "Looking" });
    await open(B);
    client.turns[0]!.say({ type: "text.delta", turnId: "t", text: ", still" });
    await open(A);
    expect(chat().messages[1]!.activity?.status).toBe("working");
    client.turns[0]!.say({ type: "text.delta", turnId: "t", text: ", here." });
    await vi.waitFor(() => expect(said()[1]).toBe("Looking, still, here.")); // gathered, so not at once
    s().stopAgent();
    await turn;
    expect(client.stopped).toEqual([chat().id]);
    expect(chat().messages[1]!.activity?.status).toBe("stopped");
  });

  it("two projects with turns at once: each hears only its own", async () => {
    const { client, s, open, send, said } = await setup();
    s().setModel(model);
    void send("in A");
    await open(B);
    s().setModel(model);
    void send("in B");
    const [a, b] = client.turns as [(typeof client.turns)[0], (typeof client.turns)[0]];
    a.say({ type: "text.delta", turnId: "t", text: "from A" });
    b.say({ type: "text.delta", turnId: "t", text: "from B" });
    expect(said()).toEqual(["in B", "from B"]);
    // Stop is for the chat shown.
    s().stopAgent();
    expect(client.stopped).toEqual([b.chatId]);
    a.end();
    await open(A);
    expect(said()).toEqual(["in A", "from A"]);
  });

  it("gives a refused request back to its own project's draft while another is open", async () => {
    const { client, s, open, send, chat } = await setup();
    s().setModel(model);
    const turn = send("Cut the pause");
    await open(B);
    client.turns[0]!.end({ status: "failed", error: "Not available.", rejected: "model" });
    await turn;
    expect(chat().draft).toBe("");
    await open(A);
    expect(chat().draft).toBe("Cut the pause");
  });
});

describe("a project's chats and its place", () => {
  it("a new project where an earlier one was starts with none of its chats, and the earlier one's turn stops", async () => {
    const { client, s, open, send, chat } = await setup();
    void send("about the old one");
    const old = chat().id;
    const file = s().project as Project;
    await open(B);
    client.createProject = async () => ({ ...file, name: "New one" });
    await s().createProject("New one", "Videos");
    expect(s().project).toMatchObject({ id: A, name: "New one" });
    expect(client.stopped).toEqual([old]);
    expect(s().chats).toHaveLength(1);
    expect(chat()).toMatchObject({ messages: [] });
    client.turns[0]!.say({ type: "text.delta", turnId: "t", text: "late" });
    expect(chat().messages).toEqual([]);
  });

  it("removing a project from Home and opening it again keeps its chats; its new name changes nothing", async () => {
    const { client, s, open, send, said } = await setup();
    const turn = send("Cut the pause");
    client.turns[0]!.end();
    await turn;
    const recent = (await client.listRecents()).find((r) => r.id === A)!;
    await open(B);
    await s().removeRecent(A);
    expect(s().chats[0]!.messages).toEqual([]);
    await s().undoRemoveRecent(recent);
    const read = client.openProject.bind(client);
    client.openProject = async (id) => ({ ...(await read(id)), name: "Renamed" });
    await open(A);
    expect(s().project?.name).toBe("Renamed");
    expect(said()[0]).toBe("Cut the pause");
  });

  it("restarting the engine keeps the shown project's chats, and a turn running through it", async () => {
    const { client, s, send, said } = await setup();
    void send("Cut the pause");
    await s().restartEngine();
    client.turns[0]!.say({ type: "text.delta", turnId: "t", text: "Done." });
    expect(said()).toEqual(["Cut the pause", "Done."]);
  });

  it("a saved model choice still starts a project that has no chats yet", async () => {
    const { s, open } = await setup();
    s().setModel("codex:gpt-b");
    expect(JSON.parse(localStorage.getItem(MODEL_KEY)!)).toMatchObject({ id: "codex:gpt-b" });
    await open(B);
    expect(s().modelId).toBe("codex:gpt-b");
  });
});

describe("an answer as it is written", () => {
  const text = (t: string): ProviderEvent => ({ type: "text.delta", turnId: "t", text: t });

  it("is shown in fewer, larger pieces, and in the order things happened", async () => {
    const { client, store, send, chat, said } = await setup();
    const turn = send("Cut the pause");
    const { say, end } = client.turns[0]!;
    let shown = 0;
    let before = said()[1];
    const stop = store.subscribe(() => {
      if (said()[1] !== before) shown++;
      before = said()[1];
    });
    for (let i = 0; i < 100; i++) say(text("a"));
    expect(said()[1]).toBe("a"); // the first at once
    await vi.waitFor(() => expect(said()[1]).toBe("a".repeat(100)));
    expect(shown).toBe(2);
    // What was said before a tool stands before it.
    say(text("b"));
    say({ type: "tool.started", turnId: "t", toolId: "x", name: "timeline_inspect", server: "tomada" });
    expect(said()[1]).toBe(`${"a".repeat(100)}b\n\n`);
    expect(chat().messages[1]!.activity!.steps).toHaveLength(1);
    end();
    await turn;
    stop();
  });

  it("loses nothing of its last piece when the turn ends, fails or is stopped", async () => {
    const { client, s, send, said } = await setup();
    for (const [i, how] of [() => client.turns[0]!.end(), () => client.turns[1]!.end({ status: "failed", error: "Lost." }), () => s().stopAgent()].entries()) {
      const turn = send(`request ${i}`);
      client.turns[i]!.say(text("the last "));
      client.turns[i]!.say(text(`word ${i}`));
      how();
      expect(said().at(-1)).toBe(`the last word ${i}`);
      await turn;
      client.turns[i]!.chatId = "ended"; // Stop looks for the running one by its chat
    }
  });

  it("loses nothing when the host is gone without ending the turn", async () => {
    const { client, send, said } = await setup();
    client.sendAgentMessage = async (_p, _c, _m, _model, on) => {
      on(text("half "));
      on(text("a sen"));
      return { delivered: true };
    };
    await send("Cut the pause");
    expect(said().at(-1)).toBe("half a sen");
  });
});
