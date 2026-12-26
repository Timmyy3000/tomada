import { expect, it } from "vitest";
import { EngineClient } from "../engineClient";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const NOW = { usage: true, feedback: true, forced_off: null, notice_shown: false, last_usage: null, feedback_sent: 1, sent_file: "C:/x/telemetry/sent.jsonl" };

async function engine(contract: string, answer: object = NOW) {
  const t = new FakeTransport();
  const calls: unknown[] = [];
  t.responder = (msg) => {
    if (msg.method === "initialize") return initResult(msg.id!);
    if (msg.params?.name === "telemetry") calls.push(msg.params.arguments);
    return toolResult(msg.id!, answer);
  };
  const client = new EngineClient(t, "C:/w", { mediaPresent: async () => true, now: () => 1 });
  await client.connect();
  // The app only takes the engine it is pinned to, which can be from before this tool.
  Object.defineProperty(client, "serverInfo", { get: () => ({ name: "tomada", version: "1", contract }) });
  return { client, calls };
}

it("reads and sets what is sent through the engine's one tool", async () => {
  const { client, calls } = await engine("0.69.0", { ...NOW, sent: [{ at: "2027-01-04T10:12:00Z", kind: "bug", text: "It answered not_found." }] });
  expect(client.unsupported("sharing")).toBeNull();
  expect(await client.sharing()).toEqual({ usage: true, feedback: true, told: false });
  await client.setSharing({ usage: false });
  await client.setSharing({ told: true });
  client.modelsUsed(["claude-opus-5-6"]);
  client.modelsUsed([]);
  expect(await client.feedbackSent()).toEqual([{ at: Date.UTC(2027, 0, 4, 10, 12), kind: "bug", text: "It answered not_found." }]);
  expect(calls).toEqual([{}, { usage: false }, { notice_shown: true }, { models: ["claude-opus-5-6"] }, {}]);
});

it("says why nothing is sent, whatever the switches say", async () => {
  expect(await (await engine("0.69.0", { ...NOW, forced_off: "environment" })).client.sharing()).toMatchObject({ off: "variable" });
  expect(await (await engine("0.69.0", { ...NOW, forced_off: "development" })).client.sharing()).toMatchObject({ off: "test" });
});

it("asks an older engine nothing", async () => {
  const { client, calls } = await engine("0.68.0");
  expect(client.unsupported("sharing")).not.toBeNull();
  client.modelsUsed(["claude-opus-5-6"]);
  await Promise.resolve();
  expect(calls).toEqual([]);
});
