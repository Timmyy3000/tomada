import { createEditorStore } from "../../../state/store";
import { versionId } from "../../../domain/versions";
import { EngineClient } from "../engineClient";
import { McpClient } from "../mcp";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/* Versions of a film with the real engine (domain/versions.ts): an edit in each, and nothing of one in the other. Runs with TOMADA_MCP set. */
const BIN = env("TOMADA_MCP");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  realpath(p: string): Promise<string>;
}

describe.skipIf(!BIN)("versions of a film (TOMADA_MCP)", { timeout: 60_000 }, () => {
  const procs: NodeTransport[] = [];
  afterAll(() => procs.forEach((p) => p.kill()));

  async function setup() {
    const fs = await nodeModule<Fs>("node:fs/promises");
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-versions-`));
    const spawn = async () => {
      const t = await spawnEngine(BIN!, root);
      procs.push(t);
      return t;
    };
    const client = new EngineClient(await spawn(), root, { mediaPresent: async () => true });
    await client.connect();
    const film = (await client.createProject({ name: "Film", folder: root })).id;
    const agent = new McpClient(await spawn(), { clientName: "codex" });
    await agent.initialize();
    const title = async (id: string, words: string, branch?: string) => {
      const status = await agent.callTool<{ head_revision: number }>("project_status", { project: film, ...(branch ? { branch } : {}) });
      await agent.callTool("edit_apply", { project: film, ...(branch ? { branch } : {}), expected_revision: status.head_revision, label: `Title ${words}`, ops: [{ op: "add_text", id, text: words, font: "DM Sans 700", size_px: 100, x: 960, y: 540, start: 0, duration: 4 }] });
    };
    return { client, film, agent, title };
  }
  const words = (p: { sequence: { layers?: { words?: string }[] } }) => (p.sequence.layers ?? []).map((l) => l.words);

  it("keeps edits, Undo and History apart, and makes main like another with one step that Undo takes back", async () => {
    const { client, film, title } = await setup();
    const store = createEditorStore(client);
    const s = () => store.getState();
    await title("a", "Both");
    await s().openProject(film);
    client.showing(film);
    expect(await s().newVersion("Für später")).toBeNull();
    const later = versionId(film, "fur-spater");
    expect(s().project!.id).toBe(later);
    client.showing(later);
    expect(s().versions.map((v) => [v.name, v.title])).toEqual([["main", "Main version"], ["fur-spater", "Für später"]]);
    expect(words(s().project!)).toEqual(["Both"]);
    expect(await s().undo()).toBe(false);

    // By hand here, by an agent there.
    const id = s().project!.sequence.layers![0]!.id;
    expect(await s().edit({ type: "layers", ids: [id], act: { do: "words", words: "Later" } }, "Changed the words")).toBe(true);
    await title("b", "Only main");
    expect(words(s().project!)).toEqual(["Later"]);
    expect(await s().openVersion("main")).toBe(true);
    client.showing(film);
    expect(words(s().project!)).toEqual(["Both", "Only main"]);
    expect((await client.historyPage(film)).rows.map((r) => r.label)).not.toContain("Changed the words");

    expect(await s().openVersion("fur-spater")).toBe(true);
    client.showing(later);
    expect(await s().undo()).toBe(true);
    expect(words(s().project!)).toEqual(["Both"]);
    expect(await s().redo()).toBe(true);
    expect(words(s().project!)).toEqual(["Later"]);

    expect(await s().useAsMain()).toBe(true);
    client.showing(film);
    expect([s().project!.id, words(s().project!)]).toEqual([film, ["Later"]]);
    expect(await s().undo()).toBe(true);
    expect(words(s().project!)).toEqual(["Both", "Only main"]);
    expect(words(await client.openProject(later))).toEqual(["Later"]);
    // In History it is a step like any other, also to go back to after others.
    await s().openVersion("main");
    client.showing(film);
    expect(await s().redo()).toBe(true);
    const made = (await client.historyPage(film)).rows.find((r) => r.like !== undefined)!;
    expect(made.like).toBe("Für später");
    expect(await s().edit({ type: "removeLayers", ids: [s().project!.sequence.layers![0]!.id] }, "Deleted the title")).toBe(true);
    expect(await s().goTo(made.id, "it")).toBe(true);
    expect(words(s().project!)).toEqual(["Later"]);

    expect(await s().renameVersion("fur-spater", "Kürzer")).toBeNull();
    expect(s().versions.map((v) => v.title)).toEqual(["Main version", "Kürzer"]);
    await expect(client.openProject(versionId(film, "nowhere"))).rejects.toMatchObject({ code: "not_found" });
  });

  it("hears of what an agent does in every version, and shows only its own", async () => {
    const { client, film, agent, title } = await setup();
    const store = createEditorStore(client);
    const s = () => store.getState();
    await title("a", "Both");
    await s().openProject(film);
    client.showing(film);
    const watch = (id: string) => client.watchChanges(id, () => void s().syncExternal(), () => {});
    let stop = watch(film);
    const { head_revision } = await agent.callTool<{ head_revision: number }>("project_status", { project: film });
    await new Promise((r) => setTimeout(r, 300));
    await agent.callTool("branch_create", { project: film, name: "try", revision: head_revision, title: "A try" });
    await vi.waitFor(() => expect(s().toast).toMatchObject({ text: "Codex made a new version, “A try”.", version: "try" }), { timeout: 3000 });
    await title("b", "In the try", "try");
    await new Promise((r) => setTimeout(r, 400));
    expect(words(s().project!)).toEqual(["Both"]);

    stop();
    expect(await s().openVersion("try")).toBe(true);
    client.showing(versionId(film, "try"));
    stop = watch(versionId(film, "try"));
    expect(words(s().project!)).toEqual(["Both", "In the try"]);
    expect(s().versions.find((v) => v.name === "try")).toMatchObject({ author: "codex", label: "Title In the try", at: expect.any(Number) });
    await new Promise((r) => setTimeout(r, 300));
    await title("c", "In main");
    await vi.waitFor(() => expect(s().toast).toMatchObject({ text: "Codex is changing the main version, not this one.", version: "main" }), { timeout: 3000 });
    await title("d", "Here", "try");
    await vi.waitFor(() => expect(words(s().project!)).toEqual(["Both", "In the try", "Here"]), { timeout: 3000 });
    stop();
    agent.close();
  });
});
