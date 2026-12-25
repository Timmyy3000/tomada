import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * What the sample film's chat asks for, against the real engine (set TOMADA_MCP) without its speech model: the words
 * came with the film (sample/README.md). If this fails, a click on its first sentence would ask for a large download.
 */
const BIN = env("TOMADA_MCP");
const FILM = "Paper boat.toma";

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  cp(from: string, to: string, o: { recursive: boolean }): Promise<void>;
  rm(p: string, o: { recursive: boolean; force: boolean }): Promise<void>;
  realpath(p: string): Promise<string>;
}
interface Status {
  head_revision: number;
  state: { timeline: { clips: { start: string; duration: string }[]; captions?: { cues: unknown[] } } };
}

describe.skipIf(!BIN)("the sample film against the real engine (TOMADA_MCP)", { timeout: 60_000 }, () => {
  let fs: Fs;
  let root: string;
  let t: NodeTransport;
  let mcp: McpClient;
  const status = () => mcp.callTool<Status>("project_status", { project: FILM, detail: "full" });
  const seconds = (v: string) => {
    const [n, d] = String(v).split("/");
    return Number(n) / Number(d ?? 1);
  };
  const long = (s: Status) => Math.max(...s.state.timeline.clips.map((c) => seconds(c.start) + seconds(c.duration)));

  beforeAll(async () => {
    fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-sample-`));
    await fs.cp("sample/Paper boat", root, { recursive: true });
    t = await spawnEngine(BIN!, root);
    mcp = new McpClient(t);
    await mcp.initialize();
  }, 60_000);

  afterAll(async () => {
    t?.close();
    await t?.exited;
    if (root) await fs.rm(root, { recursive: true, force: true });
  });

  it("cuts the pauses and the ums, and makes captions, without the speech model", async () => {
    const before = await status();
    expect(long(before)).toBeGreaterThan(25);
    const cut = await mcp.callTool<{ out: [string, ...unknown[]][]; left?: unknown[] }>("speech_tighten", { project: FILM, expected_revision: before.head_revision });
    expect(cut.out.filter(([what]) => what !== "pause")).toHaveLength(2);
    expect(cut.left ?? []).toEqual([]);
    const after = await status();
    expect(long(after)).toBeLessThan(long(before) - 5);
    await mcp.callTool("captions_make", { project: FILM, expected_revision: after.head_revision });
    expect((await status()).state.timeline.captions!.cues.length).toBeGreaterThan(4);
  });
});
