import type { AgentSendResult } from "../../adapter/client";
import type { ProviderEvent } from "../../adapter/agent";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { AgentConnection } from "../../domain/types";
import { createEditorStore, PROVIDERS_KEY } from "../store";

/** The fixture client, with the agent host's answer: both providers installed, and a turn whose end is chosen per test. */
class HostClient extends FixtureClient {
  sent: string[] = [];
  end: ProviderEvent = { type: "turn.done", turnId: "t1", status: "completed" };
  override async agentConnection(): Promise<AgentConnection> {
    const model = (id: string, provider: string) => ({ id, label: id, provider, efforts: [] });
    return { status: "connected", models: [model("claude:opus", "Claude"), model("codex:default", "Codex")], installed: { claude: true, codex: true } };
  }
  override async sendAgentMessage(_p: string, _c: string, _m: unknown, model: { id: string }, onEvent: (e: ProviderEvent) => void): Promise<AgentSendResult> {
    this.sent.push(model.id);
    onEvent({ type: "turn.started", turnId: "t1" });
    onEvent(this.end);
    return { delivered: true };
  }
}

async function setup() {
  const client = new HostClient();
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
  it("offers no model until a provider is connected, then only that provider's, kept across launches", async () => {
    const { store } = await setup();
    expect(store.getState().connection).toMatchObject({ status: "disconnected", models: [] });
    expect(store.getState().modelId).toBeNull();
    store.getState().setProviderConnected("codex", true);
    expect(store.getState().connection?.models.map((m) => m.id)).toEqual(["codex:default"]);
    expect(store.getState().modelId).toBe("codex:default");
    expect(JSON.parse(localStorage.getItem(PROVIDERS_KEY)!)).toEqual({ claude: false, codex: true });

    const next = await setup();
    expect(next.store.getState().connection?.models.map((m) => m.id)).toEqual(["codex:default"]);
    // Disconnecting the chosen provider takes its model out of the composer; another isn't picked in its place.
    next.store.getState().setProviderConnected("codex", false);
    expect(next.store.getState()).toMatchObject({ modelId: null, connection: { status: "disconnected", models: [] } });
  });

  it("never switches provider: with the other one connected too, disconnecting the chosen one leaves none chosen", async () => {
    const { store } = await setup();
    store.getState().setProviderConnected("codex", true);
    store.getState().setProviderConnected("claude", true);
    expect(store.getState().modelId).toBe("codex:default");
    store.getState().setProviderConnected("codex", false);
    expect(store.getState().modelId).toBeNull();
    expect(store.getState().connection?.models.map((m) => m.id)).toEqual(["claude:opus"]);
  });

  it("marks a provider signed out until a turn completes, and gives the request back to send again (no pause)", async () => {
    const { store, client } = await setup();
    store.getState().setProviderConnected("claude", true);
    const error = "Claude Code isn't signed in. Sign in with the Claude Code CLI, then send again.";
    client.end = { type: "turn.done", turnId: "t1", status: "failed", error, rejected: "signIn" };
    await send(store, "Cut the pause");
    expect(store.getState().agentProviders.claude).toEqual({ connected: true, signedOut: true });
    expect(store.getState().chats[0]!.draft).toBe("Cut the pause");
    expect(store.getState().chats[0]!.messages.at(-1)!.activity).toMatchObject({ status: "failed", error });
    expect(store.getState().modelId).toBe("claude:opus"); // still the user's choice, never another provider

    // Any other end says nothing about the sign-in.
    client.end = { type: "turn.done", turnId: "t1", status: "failed", error: "Overloaded" };
    await store.getState().send();
    expect(store.getState().agentProviders.claude.signedOut).toBe(true);

    client.end = { type: "turn.done", turnId: "t1", status: "completed" };
    await send(store, "Cut the pause");
    expect(client.sent).toHaveLength(3); // each send went out
    expect(store.getState().agentProviders.claude).toEqual({ connected: true, signedOut: false });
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
