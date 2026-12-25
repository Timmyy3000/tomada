import type { ImportResult } from "../../adapter/client";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { EditOp } from "../../domain/edits";
import type { MediaAsset } from "../../domain/types";
import { createEditorStore } from "../store";

const FPS = 30;
const asset = (id: string, name: string, kind: MediaAsset["kind"] = "video"): MediaAsset => ({
  id,
  name,
  kind,
  duration: 4 * FPS,
  hasAudio: kind !== "image",
  status: "ready",
  addedAt: 0,
});

/** The fixture client, plus the desktop's import of dropped paths. */
class DropClient extends FixtureClient {
  imports: (paths: string[]) => Promise<ImportResult> = async (paths) => ({
    imported: paths.map((p, i) => asset(`m-drop-${i}`, p.split(/[\\/]/).pop()!)),
    rejected: [],
  });
  importDroppedPaths(_projectId: string, paths: string[]) {
    return this.imports(paths);
  }
}

async function setup(client = new DropClient()) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  return { store, client };
}

const end = (store: Awaited<ReturnType<typeof setup>>["store"]) => Math.max(...store.getState().project!.sequence.clips.map((c) => c.start + c.duration));

describe("files dropped from the OS on the timeline", () => {
  it("imports them, then places what was imported back to back as one undoable edit, and selects none of several: the next Delete would take them all", async () => {
    const { store } = await setup();
    const at = end(store) + FPS;
    const before = store.getState().project!.sequence.clips.length;
    const ids = await store.getState().dropFilesOnTimeline(["C:\\clips\\a.mp4", "C:\\clips\\b.mp4"], at);
    const s = store.getState();
    expect(s.project!.media.map((m) => m.id)).toEqual(expect.arrayContaining(["m-drop-0", "m-drop-1"]));
    expect(ids).not.toBeNull();
    expect(s.selectedClipIds).toEqual([]);
    const placed = s.project!.sequence.clips.filter((c) => ids!.includes(c.id));
    const pictures = placed.filter((c) => c.trackId.includes("v")).sort((x, y) => x.start - y.start);
    expect(pictures.map((c) => [c.assetId, c.start])).toEqual([
      ["m-drop-0", at],
      ["m-drop-1", at + 4 * FPS],
    ]);
    expect(s.toast).toMatchObject({ text: expect.stringMatching(/^Added 2 clips at /), undoable: true });
    await store.getState().undo();
    expect(store.getState().project!.sequence.clips).toHaveLength(before);
  });

  it("selects a single one", async () => {
    const { store } = await setup();
    const ids = await store.getState().dropFilesOnTimeline(["C:\\clips\\a.mp4"], end(store) + FPS);
    expect(ids).not.toBeNull();
    expect(store.getState().selectedClipIds).toEqual(ids);
  });

  it("finds a missing file again that is imported from its new place", async () => {
    const { store, client } = await setup();
    const lost = store.getState().project!.media[0]!;
    store.setState((s) => ({ project: { ...s.project!, media: s.project!.media.map((m) => (m.id === lost.id ? { ...m, status: "missing" as const } : m)) } }));
    const before = store.getState().project!.media.length;
    client.imports = async () => ({ imported: [{ ...lost, status: "ready" as const }], rejected: [] });
    await store.getState().importDroppedPaths(["C:\\new\\place.mp4"]);
    expect(store.getState().project!.media).toHaveLength(before);
    expect(store.getState().project!.media.find((m) => m.id === lost.id)!.status).toBe("ready");
  });

  it("places nothing and says why when no file was imported", async () => {
    const client = new DropClient();
    client.imports = async () => ({ imported: [], rejected: [{ name: "notes.txt", reason: "Tomada can’t open .txt files." }] });
    const { store } = await setup(client);
    const before = store.getState().project!.sequence;
    expect(await store.getState().dropFilesOnTimeline(["C:\\notes.txt"], 0)).toBeNull();
    expect(store.getState().project!.sequence).toBe(before);
    expect(store.getState().toast?.text).toBe("Nothing placed: notes.txt wasn’t imported. Tomada can’t open .txt files.");
  });

  it("says plainly that only the desktop app imports dropped paths", async () => {
    const { store } = await setup(new FixtureClient() as DropClient);
    expect(await store.getState().dropFilesOnTimeline(["/x/a.mp4"], 0)).toBeNull();
    expect(store.getState().toast?.text).toBe("Nothing placed: a.mp4 wasn’t imported. Dropped files can only be imported in the desktop app.");
  });
});

describe("edits run one at a time", () => {
  it("starts an edit only once the one before has answered, so each is planned on the state it left", async () => {
    const client = new FixtureClient();
    const real = client.applyEdit.bind(client);
    const order: string[] = [];
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    vi.spyOn(client, "applyEdit").mockImplementation(async (id, op: EditOp, label?: string) => {
      order.push(`start ${label}`);
      if (label === "first") await gate;
      const r = await real(id, op);
      order.push(`end ${label}`);
      return r;
    });
    const { store } = await setup(client as DropClient);
    const first = store.getState().edit({ type: "delete", clipIds: ["c-beach"] }, "first", "first");
    const second = store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "second", "second");
    await Promise.resolve();
    expect(order).toEqual(["start first"]);
    release();
    expect(await Promise.all([first, second])).toEqual([true, true]);
    expect(order).toEqual(["start first", "end first", "start second", "end second"]);
  });

  it("plans a queued insert against the sequence the edit before it left", async () => {
    const { store } = await setup();
    const street = store.getState().project!.sequence.clips.find((c) => c.id === "c-street")!;
    const del = store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov");
    // Planned at once, V1 is taken there and the clip would go to V2; planned after the delete, V1 is free.
    const ins = store.getState().insertMedia("m-street", { start: street.start, duration: street.duration });
    expect(await Promise.all([del, ins])).toEqual([true, true]);
    const added = store.getState().project!.sequence.clips.find((c) => c.assetId === "m-street")!;
    expect(added).toMatchObject({ trackId: "t-v1", start: street.start });
  });
});
