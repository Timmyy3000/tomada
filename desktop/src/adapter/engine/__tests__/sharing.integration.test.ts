import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* The choice of what is sent to us, kept by the engine. Runs with TOMADA_MCP set, whose builds send nothing. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  realpath(p: string): Promise<string>;
}

describe.skipIf(!BIN)("what is sent, in the engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  it("keeps the two switches and the notice for the next start, and takes no yes from an agent", async (ctx) => {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    // Its own home is in there too: the choice of whoever runs this isn't touched.
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-sharing-`));
    const app = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      const client = new EngineClient(t, root, { mediaPresent: async () => true, now: () => 1 });
      await client.connect();
      return client;
    };
    const first = await app();
    if (first.unsupported("sharing")) return ctx.skip("the pinned engine is older than 0.69.0");
    expect(await first.sharing()).toMatchObject({ usage: true, feedback: true, told: false, off: expect.stringMatching(/test|variable/) as string });
    expect(await first.setSharing({ usage: false })).toMatchObject({ usage: false, feedback: true, told: false });
    expect(await first.setSharing({ told: true })).toMatchObject({ usage: false, told: true });
    first.modelsUsed(["claude-opus-5-6"]);
    expect(await first.feedbackSent()).toMatchObject({ count: 0 });

    // The chat's engine hears an agent: it can turn something off for the person, never on.
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const agent = new McpClient(t, { clientName: "tomada-desktop-agent-claude" });
    await agent.initialize();
    await agent.callTool("telemetry", { usage: true }).catch(() => {});
    agent.close();

    expect(await (await app()).sharing()).toMatchObject({ usage: false, feedback: true, told: true });
  });
});
