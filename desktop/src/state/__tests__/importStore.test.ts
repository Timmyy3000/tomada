import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { ImportEvent, ImportOne } from "../../adapter/importQueue";
import type { MediaAsset } from "../../domain/types";
import { createEditorStore } from "../store";

const tick = () => new Promise((r) => setTimeout(r, 0));

/** A demo client whose per-file import finishes when the test says so. */
function client() {
  const c = new FixtureClient();
  const gates = new Map<string, (a: MediaAsset | Error) => void>();
  const run: ImportOne = (_p, source, step) =>
    step("reading", () =>
      new Promise<MediaAsset>((resolve, reject) =>
        gates.set(source.name, (a) => (a instanceof Error ? reject(a) : resolve(a))),
      ),
    );
  Object.defineProperty(c, "importOne", { value: run });
  return { c, gates };
}

const asset = (id: string, name: string): MediaAsset => ({ id, name, kind: "video", duration: 30, hasAudio: false, status: "ready", addedAt: 0 });
const file = (name: string) => new File(["x"], name, { type: "video/mp4" });

describe("background import in the store", () => {
  it("shows tiles at once and turns each into an asset, never leaving a gap", async () => {
    const { c, gates } = client();
    const store = createEditorStore(c);
    await store.getState().openProject("p-walkthrough");
    const before = store.getState().project!.media.length;
    // Every state the store passes through has the file either as a tile or as an asset.
    let gap = false;
    store.subscribe((s) => {
      const tile = s.importTiles.some((t) => t.name === "new.mp4");
      const row = s.project!.media.some((m) => m.name === "new.mp4");
      if (!tile && !row) gap = true;
    });

    store.getState().enqueueFiles([file("new.mp4"), file("two.mp4")]);
    expect(store.getState().importTiles.map((t) => t.name)).toEqual(["new.mp4", "two.mp4"]);
    expect(store.getState().project!.media).toHaveLength(before);

    await tick();
    gates.get("new.mp4")!(asset("m-new", "new.mp4"));
    await tick();
    expect(store.getState().project!.media.map((m) => m.name)).toContain("new.mp4");
    expect(store.getState().importTiles.map((t) => t.name)).toEqual(["two.mp4"]);
    expect(gap).toBe(false);
  });

  it("keeps a failed file as a tile with a reason until retried", async () => {
    const { c, gates } = client();
    const store = createEditorStore(c);
    await store.getState().openProject("p-walkthrough");
    const events: ImportEvent["type"][] = [];
    store.getState().onImportEvent((e) => events.push(e.type));
    const [key] = store.getState().enqueueFiles([file("bad.mp4")]);
    await tick();
    gates.get("bad.mp4")!(new Error("This file couldn't be decoded on this computer."));
    await tick();
    expect(store.getState().importTiles).toMatchObject([{ key, stage: "failed", reason: "This file couldn't be decoded on this computer." }]);
    store.getState().retryImport(key!);
    await tick();
    gates.get("bad.mp4")!(asset("m-bad", "bad.mp4"));
    await tick();
    expect(store.getState().importTiles).toEqual([]);
    expect(store.getState().project!.media.some((m) => m.id === "m-bad")).toBe(true);
    expect(events).toEqual(["failed", "batch", "ready", "batch"]);
  });

  it("doesn't drop an asset into a different project that was opened meanwhile", async () => {
    const { c, gates } = client();
    const store = createEditorStore(c);
    await store.getState().openProject("p-walkthrough");
    store.getState().enqueueFiles([file("late.mp4")]);
    await store.getState().openProject("p-launch");
    await tick();
    gates.get("late.mp4")!(asset("m-late", "late.mp4"));
    await tick();
    expect(store.getState().project!.media.some((m) => m.id === "m-late")).toBe(false);
  });
});
