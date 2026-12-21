import { describe, expect, it, vi } from "vitest";
import { EngineClient } from "../engineClient";
import { FakeTransport, initResult } from "./fakeTransport";

const ROOT = "C:\\\\Work";
function engine() {
  const t = new FakeTransport();
  t.responder = (msg) => (msg.method === "initialize" ? initResult(msg.id!) : undefined);
  return t;
}
const settle = () => new Promise((r) => setTimeout(r, 0));

describe("the app's own engine stopping (L16)", () => {
  it("is said at once when it ends on its own, not when the app closes it", async () => {
    const t = engine();
    const client = new EngineClient(t, ROOT);
    await client.connect();
    const stopped = vi.fn();
    client.onEngineExit(stopped);
    t.exit(1, "killed");
    await settle();
    expect(stopped).toHaveBeenCalledTimes(1);

    const t2 = engine();
    const closed = new EngineClient(t2, ROOT);
    await closed.connect();
    const quiet = vi.fn();
    closed.onEngineExit(quiet);
    closed.close();
    t2.exit(0);
    await settle();
    expect(quiet).not.toHaveBeenCalled();
  });

  it("ends live-refresh watches when it stops, so they don't wait on a dead engine", async () => {
    const t = engine();
    const client = new EngineClient(t, ROOT);
    await client.connect();
    const ended = vi.fn();
    // A watch on a project that isn't open ends at once; stand in a live one by hand.
    (client as unknown as { watches: Map<string, { ended: () => void }> }).watches.set("p", { ended } as never);
    t.exit(null);
    await settle();
    expect(ended).toHaveBeenCalledTimes(1);
  });

  it("starts again on a new process with the same spawner, and a later stop of the new one is said too", async () => {
    const first = engine();
    const second = engine();
    const spawn = vi.fn(async () => second);
    const client = new EngineClient(first, ROOT, { exportEngine: spawn });
    await client.connect();
    const stopped = vi.fn();
    client.onEngineExit(stopped);
    await client.restartEngine!();
    expect(spawn).toHaveBeenCalledTimes(1);
    expect(second.sent.map((m) => m.method)).toContain("initialize");
    // The replaced process ending late changes nothing: it isn't the app's engine any more.
    first.exit(1);
    await settle();
    expect(stopped).not.toHaveBeenCalled();
    second.exit(1);
    await settle();
    expect(stopped).toHaveBeenCalledTimes(1);
  });

  it("can't restart without a spawner", () => {
    expect(new EngineClient(engine(), ROOT).restartEngine).toBeUndefined();
  });
});
