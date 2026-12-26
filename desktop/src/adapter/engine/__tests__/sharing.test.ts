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
  const { client, calls } = await engine("0.69.0", { ...NOW, recent: [{ at: "2027-01-04T10:12:00.120Z", status: "waits", message: { v: 1, kind: "idea", text: "One fade for all." } }, { at: "2027-01-03T10:12:00.120Z", status: "sent", message: { v: 1, kind: "bug", text: "It answered not_found." } }] });
  expect(client.unsupported("sharing")).toBeNull();
  expect(await client.sharing()).toEqual({ usage: true, feedback: true, told: false });
  await client.setSharing({ usage: false });
  await client.setSharing({ told: true });
  client.modelsUsed(["claude-opus-5-6"]);
  client.modelsUsed([]);
  expect(await client.feedbackSent()).toEqual({ count: 1, file: "C:/x/telemetry/sent.jsonl", reports: [{ at: Date.UTC(2027, 0, 4, 10, 12, 0, 120), kind: "idea", text: "One fade for all.", not: "waits" }, { at: Date.UTC(2027, 0, 3, 10, 12, 0, 120), kind: "bug", text: "It answered not_found." }] });
  expect(calls).toEqual([{}, { usage: false }, { notice_shown: true }, { models: ["claude-opus-5-6"] }, { recent: 50 }]);
});

it("knows how many were sent when they aren't listed", async () => {
  expect(await (await engine("0.69.0", { ...NOW, feedback_sent: 3 })).client.feedbackSent()).toEqual({ count: 3, file: NOW.sent_file });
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
