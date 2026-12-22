import { expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { AgentConnection } from "../../domain/types";
import { createEditorStore } from "../store";

it("shows a project without waiting for the agent, whose models come when it answers", async () => {
  const client = new FixtureClient();
  const answers: ((c: AgentConnection) => void)[] = [];
  client.agentConnection = () => new Promise((r) => answers.push(r)) as never;
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  expect(store.getState()).toMatchObject({ screen: "editor", busy: null, connection: null });

  // Another is opened before the first one's agent answers: that answer is no longer for what is shown.
  await store.getState().openProject("p-launch");
  const model = (id: string) => ({ id, label: id, provider: "Demo", efforts: [] }) as never;
  answers[0]!({ status: "demo", models: [model("first")] });
  await Promise.resolve();
  expect(store.getState().connection).toBeNull();
  answers[1]!({ status: "demo", models: [model("second")] });
  await vi.waitFor(() => expect(store.getState().connection?.models.map((m) => m.id)).toEqual(["second"]));
  expect(store.getState().modelId).toBe("second");
});
