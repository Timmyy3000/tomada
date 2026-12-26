import type { AgentSendResult } from "../../adapter/client";
import type { ProviderEvent } from "../../adapter/agent";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { AgentConnection, AgentModel } from "../../domain/types";
import { chatWorks, createEditorStore, MODEL_KEY, PROVIDERS_KEY } from "../store";

const row = (id: string, label: string, provider: string, more: Partial<AgentModel> = {}): AgentModel => ({ id, label, provider, efforts: [], ...more });
const CLAUDE = [row("claude:default", "Default", "Claude Code", { isDefault: true }), row("claude:claude-opus-5-6", "Claude Opus 5.6", "Claude Code", { efforts: ["low", "max"] })];
const CODEX = [row("codex:gpt-a", "GPT-A", "Codex", { efforts: ["low"], defaultEffort: "low" }), row("codex:gpt-b", "GPT-B", "Codex", { efforts: ["low", "max"], defaultEffort: "max", isDefault: true })];

/** The fixture client, with the agent host's answer: both providers installed, their lists, and a turn whose end is chosen per test. */
class HostClient extends FixtureClient {
  sent: string[] = [];
  asked: string[] = [];
  models: object[] = [];
  lists: Record<string, AgentModel[] | null> = { claude: CLAUDE, codex: CODEX };
  end: ProviderEvent = { type: "turn.done", turnId: "t1", status: "completed" };
  override async agentConnection(): Promise<AgentConnection> {
    return { status: "connected", models: [row("claude:default", "Claude Code default", "Claude Code", { isDefault: true }), row("codex:default", "Codex default", "Codex", { isDefault: true })], installed: { claude: true, codex: true } };
  }
  async agentModels(_p: string, provider: "claude" | "codex"): Promise<AgentModel[] | null> {
    this.asked.push(provider);
    return this.lists[provider]!;
  }
  override async sendAgentMessage(_p: string, _c: string, _m: unknown, model: { id: string }, onEvent: (e: ProviderEvent) => void): Promise<AgentSendResult> {
    this.sent.push(model.id);
    this.models.push(model);
    onEvent({ type: "turn.started", turnId: "t1" });
    onEvent(this.end);
    return { delivered: true };
  }
}

const settled = () => new Promise((r) => setTimeout(r, 0));
async function setup(client = new HostClient()) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  return { store, client };
}

const send = async (store: Awaited<ReturnType<typeof setup>>["store"], text: string) => {
  store.getState().setDraft(text);
  await store.getState().send();
};

beforeEach(() => localStorage.clear());

describe("AI providers (24B, C, M; decision 0041)", () => {
  it("offers no model until a provider is connected, then its own list, starting on its default", async () => {
    const { store, client } = await setup();
    expect(store.getState().connection).toMatchObject({ status: "disconnected", models: [] });
    expect(store.getState().modelId).toBeNull();
    expect(client.asked).toEqual([]); // nothing is started for a provider that isn't connected
    store.getState().setProviderConnected("codex", true);
    // Usable at once on Codex's own default, before the list has come.
    expect(store.getState()).toMatchObject({ modelId: "codex:default", modelLists: { codex: "loading" } });
    await settled();
    expect(store.getState().connection?.models).toEqual(CODEX);
    // The same default, now by name, at the effort the user's Codex is set to. Not a switch, so nothing is said.
    expect(store.getState()).toMatchObject({ modelId: "codex:gpt-b", effort: "max", toast: null });
    expect(JSON.parse(localStorage.getItem(PROVIDERS_KEY)!)).toEqual({ claude: false, codex: true });
    // Disconnecting the chosen provider takes its models out; none is picked in its place.
    store.getState().setProviderConnected("codex", false);
    expect(store.getState()).toMatchObject({ modelId: null, connection: { status: "disconnected", models: [] } });
  });

  it("never switches provider: with the other one connected too, disconnecting the chosen one leaves none chosen", async () => {
    const { store } = await setup();
    store.getState().setProviderConnected("codex", true);
    store.getState().setProviderConnected("claude", true);
    store.getState().setProviderConnected("codex", false);
    await settled(); // the other's list coming in doesn't choose one either
    expect(store.getState().modelId).toBeNull();
    expect(store.getState().connection?.models).toEqual(CLAUDE);
  });

  it("keeps the chosen model and effort across launches, and names it before its list has come", async () => {
    const { store } = await setup();
    store.getState().setProviderConnected("claude", true);
    store.getState().setProviderConnected("codex", true);
    await settled();
    store.getState().setModel("claude:claude-opus-5-6");
    expect(store.getState().effort).toBeNull(); // Claude doesn't say what it runs at
    store.getState().setEffort("max");

    const next = await setup();
    expect(next.store.getState()).toMatchObject({ modelId: "claude:claude-opus-5-6", effort: "max" });
    expect(next.store.getState().connection?.models.find((m) => m.id === "claude:claude-opus-5-6")?.label).toBe("Claude Opus 5.6");
    await send(next.store, "go");
    expect(next.client.sent).toEqual(["claude:claude-opus-5-6"]);
    await settled();
    expect(next.store.getState()).toMatchObject({ modelId: "claude:claude-opus-5-6", effort: "max", toast: null });

    // An effort only the last model ran at by default doesn't follow; a picked one does, where the next model has it.
    next.store.getState().setModel("codex:gpt-b");
    expect(next.store.getState().effort).toBe("max");
    next.store.getState().setModel("codex:gpt-a");
    expect(next.store.getState().effort).toBe("low");
    next.store.getState().setModel("claude:claude-opus-5-6");
    expect(next.store.getState().effort).toBeNull();
  });

  it("falls back to the provider's default, and says so, when the saved model is no longer offered", async () => {
    localStorage.setItem(PROVIDERS_KEY, JSON.stringify({ claude: true, codex: true }));
    localStorage.setItem(MODEL_KEY, JSON.stringify({ id: "codex:gpt-old", label: "GPT-Old", effort: "low" }));
    const { store } = await setup();
    await settled();
    expect(store.getState()).toMatchObject({ modelId: "codex:gpt-b", effort: "max" });
    expect(store.getState().toast?.text).toBe("GPT Old is no longer offered by Codex. Now using its default, GPT-B.");
    // Said once.
    const again = await setup();
    await settled();
    expect(again.store.getState()).toMatchObject({ modelId: "codex:gpt-b", toast: null });
  });

  it("drops a saved effort once the list says the model has none, and sends none", async () => {
    localStorage.setItem(PROVIDERS_KEY, JSON.stringify({ codex: true }));
    localStorage.setItem(MODEL_KEY, JSON.stringify({ id: "codex:gpt-a", label: "GPT-A", effort: "max" }));
    const client = new HostClient();
    client.lists.codex = null;
    const { store } = await setup(client);
    await settled();
    expect(store.getState().effort).toBe("max"); // only a list can say it's gone
    client.lists.codex = [row("codex:gpt-a", "GPT-A", "Codex"), CODEX[1]!];
    store.getState().loadModels();
    await settled();
    expect(store.getState()).toMatchObject({ modelId: "codex:gpt-a", effort: null });
    await send(store, "go");
    expect(client.models).toEqual([{ id: "codex:gpt-a" }]);
  });

  it("gives the request back when the model isn't available, and leaves the choice to the user", async () => {
    const { store, client } = await setup();
    store.getState().setProviderConnected("codex", true);
    await settled();
    store.getState().setModel("codex:gpt-a");
    client.end = { type: "turn.done", turnId: "t1", status: "failed", error: "The model gpt-a isn’t available to Codex here. Choose another model, then send again.", rejected: "model" };
    await send(store, "Cut the pause");
    expect(store.getState().chats[0]!.draft).toBe("Cut the pause");
    expect(store.getState()).toMatchObject({ modelId: "codex:gpt-a", agentProviders: { codex: { connected: true, signedOut: false } } });
  });

  it("without a list, keeps the provider on its own default and the saved model, and asks again when the picker opens", async () => {
    localStorage.setItem(PROVIDERS_KEY, JSON.stringify({ codex: true }));
    localStorage.setItem(MODEL_KEY, JSON.stringify({ id: "codex:gpt-a", label: "GPT-A", effort: null }));
    const client = new HostClient();
    client.lists.codex = null;
    const { store } = await setup(client);
    await settled();
    expect(store.getState()).toMatchObject({ modelId: "codex:gpt-a", modelLists: { codex: "failed" }, toast: null });
    expect(store.getState().connection?.models.map((m) => m.label)).toEqual(["Codex default", "GPT A"]);
    client.lists.codex = CODEX;
    store.getState().loadModels();
    await settled();
    expect(store.getState().connection?.models).toEqual(CODEX);
    store.getState().loadModels();
    expect(client.asked).toEqual(["codex", "codex"]); // a list that came isn't asked for again
  });

  it("waits for a saved model whose provider isn't connected, rather than start on another provider", async () => {
    localStorage.setItem(PROVIDERS_KEY, JSON.stringify({ codex: true }));
    localStorage.setItem(MODEL_KEY, JSON.stringify({ id: "claude:claude-opus-5-6", label: "Opus", effort: null }));
    const { store } = await setup();
    await settled();
    expect(store.getState().modelId).toBeNull();
    store.getState().setProviderConnected("claude", true);
    expect(store.getState().modelId).toBe("claude:claude-opus-5-6");
  });

  it("marks a provider signed out until a turn completes, and gives the request back to send again (no pause)", async () => {
    const { store, client } = await setup();
    store.getState().setProviderConnected("claude", true);
    const error = "Claude Code isn't signed in. Sign in, then send again.";
    client.end = { type: "turn.done", turnId: "t1", status: "failed", error, rejected: "signIn" };
    await send(store, "Cut the pause");
    expect(store.getState().agentProviders.claude).toEqual({ connected: true, signedOut: true });
    expect(store.getState().chats[0]!.draft).toBe("Cut the pause");
    expect(store.getState().chats[0]!.messages.at(-1)!.activity).toMatchObject({ status: "failed", error });
    expect(store.getState().modelId).toBe("claude:default"); // still the user's choice, never another provider

    // Any other end says nothing about the sign-in.
    client.end = { type: "turn.done", turnId: "t1", status: "failed", error: "Overloaded" };
    await store.getState().send();
    expect(store.getState().agentProviders.claude.signedOut).toBe(true);

    client.end = { type: "turn.done", turnId: "t1", status: "completed" };
    await send(store, "Cut the pause");
    expect(client.sent).toHaveLength(3); // each send went out
    expect(store.getState().agentProviders.claude).toEqual({ connected: true, signedOut: false });
  });

  it("uses the one the chat was just set up with, though another was used before, and hears that it's installed now", async () => {
    const client = new HostClient();
    let codex = false;
    const both = client.agentConnection.bind(client);
    client.agentConnection = async () => {
      const all = await both();
      return codex ? all : { ...all, models: all.models.slice(0, 1), installed: { claude: true, codex: false } };
    };
    const { store } = await setup(client);
    store.getState().setProviderConnected("claude", true);
    await settled();
    expect(store.getState().modelId).toBe("claude:default");
    codex = true;
    store.getState().chatIsReady("codex");
    await settled();
    expect(store.getState()).toMatchObject({ connection: { status: "connected", installed: { codex: true } }, modelId: "codex:gpt-b" });
    await send(store, "Cut the pause");
    expect(client.sent).toEqual(["codex:gpt-b"]);
  });

  it("says that one isn't signed in before anything is sent, but not of one that runs on a key of the person's own", async () => {
    localStorage.setItem(PROVIDERS_KEY, JSON.stringify({ claude: true, codex: true }));
    const client = Object.assign(new HostClient(), { chatProgram: async () => ({ installed: true, signedIn: false }) });
    client.lists.codex = CODEX.map((m) => ({ ...m, ownKey: true }));
    const { store } = await setup(client);
    await settled();
    await settled();
    expect(store.getState().agentProviders).toEqual({ claude: { connected: true, signedOut: true }, codex: { connected: true, signedOut: false } });
    expect(client.sent).toEqual([]);
  });

  it("calls Codex signed out only once its list says that it needs a sign-in, and forgets no answer over a missing one", async () => {
    localStorage.setItem(PROVIDERS_KEY, JSON.stringify({ codex: true }));
    let signedIn: boolean | null = false;
    const client = Object.assign(new HostClient(), { chatProgram: async () => ({ installed: true, signedIn }) });
    client.lists.codex = null;
    const { store } = await setup(client);
    await settled();
    await settled();
    expect(store.getState().agentProviders.codex.signedOut).toBe(false);
    client.lists.codex = CODEX;
    store.getState().loadModels();
    await settled();
    await settled();
    expect(store.getState().agentProviders.codex.signedOut).toBe(true);
    signedIn = null;
    await store.getState().lookAt("codex");
    signedIn = true;
    await store.getState().lookAt("codex");
    expect(store.getState().agentProviders.codex.signedOut).toBe(false);
  });

  it("keeps this film's model when the chat is set up again, though another was chosen last", async () => {
    localStorage.setItem(PROVIDERS_KEY, JSON.stringify({ claude: true }));
    const { store } = await setup();
    await settled();
    store.getState().setModel("claude:claude-opus-5-6");
    localStorage.setItem(MODEL_KEY, JSON.stringify({ id: "claude:other", label: "Other", effort: null }));
    store.getState().chatIsReady("claude");
    expect(store.getState().modelId).toBe("claude:claude-opus-5-6");
    await settled();
    expect(store.getState()).toMatchObject({ modelId: "claude:claude-opus-5-6", toast: null });
  });

  it("leaves the model and the chat where they are when the person signs in again to one of them", async () => {
    const signedInAnew = vi.fn();
    const { store } = await setup(Object.assign(new HostClient(), { signedInAnew }));
    store.getState().setProviderConnected("claude", true);
    store.getState().setProviderConnected("codex", true);
    await settled();
    store.getState().setModel("codex:gpt-a");
    const saved = localStorage.getItem(MODEL_KEY);
    for (const again of ["claude", "codex"] as const) {
      store.getState().chatIsReady(again, true);
      await settled();
      expect(store.getState()).toMatchObject({ modelId: "codex:gpt-a", toast: null });
      expect(localStorage.getItem(MODEL_KEY)).toBe(saved);
      expect(signedInAnew).toHaveBeenLastCalledWith(again);
    }
  });

  it.each([
    ["connected, nothing more known", {}, undefined, true],
    ["signed in", {}, { installed: true, signedIn: true }, true],
    ["one that doesn't say", {}, { installed: true, signedIn: null }, true],
    ["not connected", { connected: false }, { installed: true, signedIn: true }, false],
    ["refused", { signedOut: true }, { installed: true, signedIn: true }, false],
    ["signed out", {}, { installed: true, signedIn: false }, false],
    ["gone from the computer", {}, { installed: false, signedIn: null }, false],
  ])("knows whether the chat works: %s", (_, state, program, works) => {
    const { getState, setState } = createEditorStore(new HostClient());
    setState({ agentProviders: { ...getState().agentProviders, codex: { connected: true, signedOut: false, ...state } }, programs: program ? { codex: program } : {} });
    expect(chatWorks(getState(), "codex")).toBe(works);
    // On a key of their own, "not signed in" says nothing.
    setState({ connection: { status: "connected", models: [{ ...CODEX[0]!, ownKey: true }] } });
    expect(chatWorks(getState(), "codex")).toBe(works || program?.signedIn === false);
  });

  it("hears of one that was set up while a request ran, once that is done", async () => {
    let there = false;
    let done!: () => void;
    const client = Object.assign(new HostClient(), { chatProgram: async () => ({ installed: true, signedIn: true }) });
    const both = client.agentConnection.bind(client);
    client.agentConnection = async () => {
      const all = await both();
      return there ? all : { ...all, models: all.models.slice(0, 1), installed: { claude: true, codex: false } };
    };
    const { store } = await setup(client);
    store.getState().setProviderConnected("claude", true);
    await settled();
    const answer = client.sendAgentMessage.bind(client);
    client.sendAgentMessage = async (...a) => {
      await new Promise<void>((r) => (done = r));
      return answer(...a);
    };
    const sent = send(store, "Cut the pause");
    await settled();
    await store.getState().lookAt("codex"); // as the setup does
    store.getState().chatIsReady("codex");
    await settled();
    expect(store.getState().modelId).toBe("claude:default"); // its host works and isn't started anew
    there = true;
    done();
    await sent;
    await settled();
    expect(store.getState().modelId).toBe("codex:gpt-b");

    // But not over what was chosen meanwhile.
    there = false;
    store.getState().setProviderConnected("codex", false);
    await store.getState().openProject("p-walkthrough");
    await settled();
    store.getState().setModel("claude:default");
    const again = send(store, "And the next");
    await settled();
    store.getState().chatIsReady("codex");
    await settled();
    store.getState().setModel("claude:claude-opus-5-6");
    there = true;
    done();
    await again;
    await settled();
    expect(store.getState().modelId).toBe("claude:claude-opus-5-6");
  });

  it("keeps the choice made on Home for the next film", async () => {
    localStorage.setItem(PROVIDERS_KEY, JSON.stringify({ claude: true }));
    localStorage.setItem(MODEL_KEY, JSON.stringify({ id: "claude:claude-opus-5-6", label: "Opus", effort: null }));
    const store = createEditorStore(new HostClient());
    store.getState().chatIsReady("codex");
    await store.getState().openProject("p-walkthrough");
    await settled();
    expect(store.getState().modelId).toBe("codex:gpt-b");
  });

  it("doesn't call a gateway or key failure signed out, and gives the request back", async () => {
    const { store, client } = await setup();
    store.getState().setProviderConnected("claude", true);
    client.end = { type: "turn.done", turnId: "t1", status: "failed", error: "Claude rejected its sign-in. Check your gateway or key settings.", rejected: "key" };
    await send(store, "Cut the pause");
    expect(store.getState().agentProviders.claude).toEqual({ connected: true, signedOut: false });
    expect(store.getState().chats[0]!.draft).toBe("Cut the pause");
    expect(store.getState().chats[0]!.messages.at(-1)!.activity).toMatchObject({ status: "failed" });
    await store.getState().send();
    expect(client.sent).toHaveLength(2);
  });
});
