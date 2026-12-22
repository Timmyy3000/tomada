import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore } from "../../state/store";
import { EXTERNAL_CHECK_MS, EXTERNAL_RETRY_MS, watchExternalChanges } from "../externalChanges";

let visibility: DocumentVisibilityState = "visible";
const setVisibility = (v: DocumentVisibilityState) => {
  visibility = v;
  document.dispatchEvent(new Event("visibilitychange"));
};

beforeEach(() => {
  vi.useFakeTimers();
  visibility = "visible";
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => visibility });
});
afterEach(() => {
  vi.useRealTimers();
  delete (document as unknown as { visibilityState?: unknown }).visibilityState;
  document.documentElement.removeAttribute("data-item-dragging");
});

describe("watchExternalChanges", () => {
  it("checks about once a second while visible, at once on focus, never while hidden, and stops on close", async () => {
    const sync = vi.fn(async () => {});
    const stop = watchExternalChanges(sync);
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 3);
    expect(sync).toHaveBeenCalledTimes(3);

    setVisibility("hidden");
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 5);
    window.dispatchEvent(new Event("focus"));
    expect(sync).toHaveBeenCalledTimes(3);

    // Shown again: one check now, then the timer resumes.
    setVisibility("visible");
    expect(sync).toHaveBeenCalledTimes(4);
    await vi.advanceTimersByTimeAsync(0); // that check settles
    window.dispatchEvent(new Event("focus"));
    expect(sync).toHaveBeenCalledTimes(5);
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS);
    expect(sync).toHaveBeenCalledTimes(6);

    stop();
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 5);
    window.dispatchEvent(new Event("focus"));
    expect(sync).toHaveBeenCalledTimes(6);
  });

  it("waits while something is being dragged, and checks on the first tick after", async () => {
    const sync = vi.fn(async () => {});
    const stop = watchExternalChanges(sync);
    document.documentElement.setAttribute("data-item-dragging", "");
    const timeline = document.body.appendChild(document.createElement("div"));
    timeline.setAttribute("data-dragging", "move");
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 3);
    document.documentElement.removeAttribute("data-item-dragging");
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 2);
    expect(sync).not.toHaveBeenCalled();
    timeline.remove();
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS);
    expect(sync).toHaveBeenCalledTimes(1);
    stop();
  });

  it("never stacks checks: a slow one is not joined by the next tick", async () => {
    let finish = () => {};
    const sync = vi.fn(() => new Promise<void>((r) => (finish = r)));
    const stop = watchExternalChanges(sync);
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 4);
    expect(sync).toHaveBeenCalledTimes(1);
    finish();
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS);
    expect(sync).toHaveBeenCalledTimes(2);
    stop();
  });
});

describe("store.syncExternal", () => {
  class Watched extends FixtureClient {
    elsewhere = false;
    async changedElsewhere() {
      return this.elsewhere;
    }
  }

  it("reloads only when the head moved elsewhere, keeping selection and playhead, and says so", async () => {
    vi.useRealTimers();
    const client = new Watched();
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    const clip = store.getState().project!.sequence.clips[0]!.id;
    store.getState().selectClips([clip]);
    store.getState().seek(40);
    const reopen = vi.spyOn(client, "openProject");

    expect(await store.getState().syncExternal()).toBe(false);
    expect(reopen).not.toHaveBeenCalled();
    expect(store.getState().toast).toBeNull();

    client.elsewhere = true;
    expect(await store.getState().syncExternal()).toBe(true);
    expect(reopen).toHaveBeenCalledTimes(1);
    expect(store.getState().toast?.text).toBe("Updated from agent");
    expect(store.getState().selectedClipIds).toEqual([clip]);
    expect(store.getState().frame).toBe(40);
  });

  it("never replaces an export in progress or a result with Details; a plain or Undo status gives way", async () => {
    vi.useRealTimers();
    const client = new Watched();
    client.elsewhere = true;
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    const keep = [
      { id: 90, text: "Exporting Walkthrough… Edits wait until it’s done.", undoable: false, startedAt: 1 },
      { id: 91, text: "Exported Walkthrough.mp4.", undoable: false, detail: "exports/Walkthrough.mp4", detailLabel: "Saved to:" },
    ];
    for (const toast of keep) {
      store.setState({ toast });
      expect(await store.getState().syncExternal()).toBe(true);
      expect(store.getState().toast).toEqual(toast);
    }
    store.setState({ toast: { id: 92, text: "Deleted beach.mov", undoable: true } });
    await store.getState().syncExternal();
    expect(store.getState().toast).toMatchObject({ text: "Updated from agent", undoable: false });
    // An edit's commit notes are Details on an Undo status: it gives way too, or its Undo would take the agent's edit.
    store.setState({ toast: { id: 93, text: "Trimmed the end of beach.mov", undoable: true, detail: "level change shortened", detailLabel: "The engine also changed:" } });
    await store.getState().syncExternal();
    expect(store.getState().toast).toMatchObject({ text: "Updated from agent", undoable: false });
    expect(store.getState().toast).not.toHaveProperty("detail");
  });

  it("never replaces a Locate or Copy into workspace outcome: the relink's own commit is seen as a change too (L16)", async () => {
    vi.useRealTimers();
    const client = new Watched();
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    const asset = store.getState().project!.media.find((m) => m.kind === "video")!;
    store.setState({ project: { ...store.getState().project!, media: store.getState().project!.media.map((m) => (m.id === asset.id ? { ...m, status: "missing" as const } : m)) } });
    Object.assign(client, { locateMedia: async () => ({ ...asset, status: "ready" as const }) });
    expect(await store.getState().fixMedia(asset.id)).toBe(true);
    const found = `Found ${asset.name}. Its clips play from there.`;
    expect(store.getState().toast?.text).toBe(found);
    client.elsewhere = true;
    expect(await store.getState().syncExternal()).toBe(true);
    expect(store.getState().toast?.text).toBe(found);
  });

  it("does nothing for a client that can't watch (demo mode)", async () => {
    vi.useRealTimers();
    const client = new FixtureClient();
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    const reopen = vi.spyOn(client, "openProject");
    expect(await store.getState().syncExternal()).toBe(false);
    expect(reopen).not.toHaveBeenCalled();
  });
});

describe("watchExternalChanges, pushed", () => {
  const pushed = () => {
    const h = { notify: () => {}, ended: () => {}, stopped: false };
    const subscribe = (notify: () => void, ended: () => void) => {
      Object.assign(h, { notify, ended });
      return () => void (h.stopped = true);
    };
    return { h, subscribe };
  };

  it("syncs on each notice and never on a timer, until the watch ends and polling takes over", async () => {
    const sync = vi.fn(async () => {});
    const { h, subscribe } = pushed();
    const stop = watchExternalChanges(sync, () => false, subscribe);
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 5);
    expect(sync).not.toHaveBeenCalled();
    h.notify();
    expect(sync).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 3);
    expect(sync).toHaveBeenCalledTimes(1);
    h.ended();
    expect(sync).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 2);
    expect(sync).toHaveBeenCalledTimes(4);
    stop();
    expect(h.stopped).toBe(true);
  });

  it("keeps a notice that arrives mid-drag, mid-sync or while hidden, and syncs it as soon as it can", async () => {
    let finish = () => {};
    const sync = vi.fn(() => new Promise<void>((r) => (finish = r)));
    let busy = true;
    const { h, subscribe } = pushed();
    const stop = watchExternalChanges(sync, () => busy, subscribe);
    h.notify();
    await vi.advanceTimersByTimeAsync(EXTERNAL_RETRY_MS * 3);
    expect(sync).not.toHaveBeenCalled();
    busy = false;
    await vi.advanceTimersByTimeAsync(EXTERNAL_RETRY_MS);
    expect(sync).toHaveBeenCalledTimes(1);

    h.notify(); // during that sync
    await vi.advanceTimersByTimeAsync(EXTERNAL_RETRY_MS * 3);
    expect(sync).toHaveBeenCalledTimes(1);
    finish();
    await vi.advanceTimersByTimeAsync(0);
    expect(sync).toHaveBeenCalledTimes(2);
    finish();
    await vi.advanceTimersByTimeAsync(0);

    setVisibility("hidden");
    h.notify();
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 3);
    expect(sync).toHaveBeenCalledTimes(2);
    setVisibility("visible");
    expect(sync).toHaveBeenCalledTimes(3);
    finish();
    await vi.advanceTimersByTimeAsync(EXTERNAL_CHECK_MS * 3);
    expect(sync).toHaveBeenCalledTimes(3); // nothing more pending, and no timer
    stop();
  });
});
