import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore, selectActiveChat, settingsRefusal } from "../store";

async function opened() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  return store;
}

describe("editor store", () => {
  it("opens the demo project into the editor", async () => {
    const store = await opened();
    expect(store.getState().screen).toBe("editor");
    expect(store.getState().project?.name).toBe("First walkthrough");
  });

  it("reports a missing project instead of opening it", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-harbor");
    expect(store.getState().screen).toBe("home");
    expect(store.getState().homeError).toMatch(/isn’t at/);
  });

  it("links clip selection to its media asset", async () => {
    const store = await opened();
    store.getState().selectClips(["c-product"]);
    expect(store.getState().selectedAssetId).toBe("m-product");
  });

  it("edits are undoable and redoable through the client", async () => {
    const store = await opened();
    await store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov");
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-street")).toBe(false);
    expect(store.getState().toast?.text).toBe("Deleted street.mov");
    await store.getState().undo();
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-street")).toBe(true);
    await store.getState().redo();
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-street")).toBe(false);
  });

  it("source preview and return keep the timeline position", async () => {
    const store = await opened();
    store.getState().seek(360);
    store.getState().previewSource("m-harbor");
    store.getState().seek(60);
    expect(store.getState().source?.frame).toBe(60);
    store.getState().backToTimeline();
    expect(store.getState().frame).toBe(360);
    expect(store.getState().project!.sequence.clips).toHaveLength(8);
  });

  it("keeps a draft per chat and freezes references on send", async () => {
    const store = await opened();
    const s = store.getState;
    s().setDraft("first draft");
    const firstId = s().activeChatId!;
    s().newChat();
    expect(selectActiveChat(s())?.draft).toBe("");
    s().switchChat(firstId);
    expect(selectActiveChat(s())?.draft).toBe("first draft");

    s().addReference({ id: "r1", target: { kind: "range", start: 330, end: 420, label: "0:11–0:14" } });
    await s().send();
    const chat = selectActiveChat(s())!;
    expect(chat.messages[0]!.references[0]!.target).toMatchObject({ kind: "range", start: 330 });
    expect(chat.messages[0]!.delivery).toBe("not-sent");
    expect(chat.messages[1]!.role).toBe("system");
    expect(chat.draft).toBe("");
  });

  it("model change keeps a supported effort or drops it", async () => {
    const store = await opened();
    store.getState().setEffort("Low");
    store.getState().setModel("claude-sonnet");
    expect(store.getState().effort).toBe("Low");
    store.getState().setModel("fast");
    expect(store.getState().effort).toBeNull();
  });
});

describe("batch edits", () => {
  it("undo reverts picture and linked sound together", async () => {
    const store = await opened();
    const before = store.getState().project!.sequence.clips.length;
    await store.getState().edit(
      {
        type: "batch",
        ops: [
          { type: "insert", id: "x1", clip: { trackId: "t-v1", assetId: "m-harbor", start: 960, sourceIn: 0, duration: 90, linkId: "lx" } },
          { type: "insert", id: "x2", clip: { trackId: "t-a1", assetId: "m-harbor", start: 960, sourceIn: 0, duration: 90, linkId: "lx" } },
        ],
      },
      "Added harbor.mp4 at 0:32",
    );
    expect(store.getState().project!.sequence.clips.length).toBe(before + 2);
    await store.getState().undo();
    expect(store.getState().project!.sequence.clips.length).toBe(before);
  });
});

describe("pick on timeline", () => {
  it("adds the picked clip to the chat that started picking and keeps the draft", async () => {
    const store = await opened();
    const s = store.getState;
    s().setDraft("Tighten ");
    s().seek(90);
    s().selectClips(["c-street"]);
    s().startPick();
    expect(s().picking).not.toBeNull();
    s().completePick({ kind: "clip", clipId: "c-product", label: "product.mp4", trackRef: "V2", start: 360, end: 600 });
    const chat = selectActiveChat(s())!;
    expect(chat.draft).toBe("Tighten ");
    expect(chat.draftReferences).toHaveLength(1);
    expect(s().picking).toBeNull();
    expect(s().selectedClipIds).toEqual(["c-street"]);
    expect(s().frame).toBe(90);
  });

  it("Esc cancels without adding anything", async () => {
    const store = await opened();
    store.getState().startPick();
    store.getState().cancelPick();
    expect(store.getState().picking).toBeNull();
    expect(selectActiveChat(store.getState())!.draftReferences).toHaveLength(0);
  });

  it("solo makes other tracks inaudible", async () => {
    const { isAudible } = await import("../../domain/edits");
    const store = await opened();
    await store.getState().edit({ type: "track", trackId: "t-a1", patch: { soloed: true } }, "Soloed A1");
    const seq = store.getState().project!.sequence;
    expect(isAudible(seq, "t-a1")).toBe(true);
    expect(isAudible(seq, "t-v1")).toBe(false);
  });
});

describe("pick mode guards", () => {
  it("pauses playback and ignores seek, step, play and edits while picking", async () => {
    const store = await opened();
    const s = store.getState;
    s().seek(100);
    s().setPlaying(true);
    s().startPick();
    expect(s().playing).toBe(false);
    s().seek(500);
    s().step(1);
    s().togglePlay();
    await s().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov");
    expect(s().frame).toBe(100);
    expect(s().playing).toBe(false);
    expect(s().project!.sequence.clips.some((c) => c.id === "c-street")).toBe(true);
    s().cancelPick();
    s().seek(500);
    expect(s().frame).toBe(500);
  });
});

describe("pick outcomes", () => {
  it("records added, duplicate and cancelled", async () => {
    const store = await opened();
    const s = store.getState;
    const target = { kind: "range" as const, start: 330, end: 420, label: "0:11–0:14" };
    s().startPick();
    s().completePick(target);
    expect(s().lastPick).toMatchObject({ outcome: "added", n: 1 });
    s().startPick();
    s().completePick(target);
    expect(s().lastPick).toMatchObject({ outcome: "duplicate", n: 2 });
    expect(selectActiveChat(s())!.draftReferences).toHaveLength(1);
    s().startPick();
    s().cancelPick();
    expect(s().lastPick).toMatchObject({ outcome: "cancelled", n: 3 });
  });
});

function rejectingClient() {
  const client = new FixtureClient();
  client.createProjectFromFiles = async () => ({
    project: await client.createProject({ name: "clip", folder: "~/Tomada" }),
    result: { imported: [], rejected: [{ name: "notes.txt", reason: "Not a media file." }] },
  });
  return client;
}

describe("review fixes: isolation and history", () => {
  it("drops an import that finishes after switching to another project", async () => {
    const client = new FixtureClient();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const real = client.importFiles.bind(client);
    client.importFiles = async (id, files) => {
      await gate;
      return {
        ...(await real(id, files)),
        imported: [{ id: "m-late", name: "late.mp4", kind: "video", duration: 30, hasAudio: false, status: "ready", addedAt: 0 }],
      };
    };
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    const pending = store.getState().importFiles([]);
    await store.getState().createProject("Other", "~/Tomada");
    release();
    await pending;
    expect(store.getState().project!.name).toBe("Other");
    expect(store.getState().project!.media.some((m) => m.id === "m-late")).toBe(false);
  });

  it("keeps an import that finishes after the same project is reopened", async () => {
    const client = new FixtureClient();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const real = client.importFiles.bind(client);
    client.importFiles = async (id, files) => {
      await gate;
      return {
        ...(await real(id, files)),
        imported: [{ id: "m-street", name: "street.mov", kind: "video", duration: 240, hasAudio: true, status: "ready", addedAt: 0 }, { id: "m-late", name: "late.mp4", kind: "video", duration: 30, hasAudio: false, status: "ready", addedAt: 0 }],
      };
    };
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    const pending = store.getState().importFiles([]);
    await store.getState().openProject("p-walkthrough");
    release();
    await pending;
    expect(store.getState().project!.media.filter((m) => m.id === "m-late")).toHaveLength(1);
    // An asset the reopened project already lists is not added twice.
    expect(store.getState().project!.media.filter((m) => m.id === "m-street")).toHaveLength(1);
  });

  it("an edit that changes nothing records no undo step", async () => {
    const store = await opened();
    const s = store.getState;
    // product.mp4 already uses its whole source, so +1 at the end clamps to zero.
    await s().edit({ type: "trim", clipId: "c-product", edge: "end", delta: 1 }, "Extended");
    expect(s().canUndo).toBe(false);
    expect(s().toast?.undoable).toBe(false);
  });

  it("Home import rejections arrive in the same update that opens the editor", async () => {
    const client = rejectingClient();
    const store = createEditorStore(client);
    let atEntry: unknown = "never";
    const stop = store.subscribe((st) => {
      if (st.screen === "editor" && atEntry === "never") atEntry = st.lastImport;
    });
    await store.getState().createFromFiles([new File(["x"], "clip.mp4", { type: "video/mp4" })]);
    stop();
    expect(atEntry).toMatchObject({ rejected: [{ name: "notes.txt" }] });
  });

  it("a Home import rejection is not carried into the next project", async () => {
    const store = createEditorStore(rejectingClient());
    await store.getState().createFromFiles([new File(["x"], "clip.mp4", { type: "video/mp4" })]);
    expect(store.getState().lastImport).not.toBeNull();
    await store.getState().openProject("p-walkthrough");
    expect(store.getState().lastImport).toBeNull();
  });

  it("an open asked while a slow start from files runs is ignored: busy stays until the start finishes, and nothing is left behind", async () => {
    const client = new FixtureClient();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const real = client.createProjectFromFiles.bind(client);
    client.createProjectFromFiles = async (files) => {
      await gate;
      return real(files);
    };
    const store = createEditorStore(client);
    const pending = store.getState().createFromFiles([new File(["x"], "clip.png", { type: "image/png" })]);
    const open = vi.spyOn(client, "openProject");
    await store.getState().openProject("p-walkthrough");
    expect(open).not.toHaveBeenCalled();
    expect(store.getState().busy).toMatch(/^Importing/);
    release();
    await pending;
    expect(store.getState().project!.name).not.toBe("First walkthrough");
    expect(store.getState().busy).toBeNull();
  });

  it("a new project asked during a slow open is refused with a reason: nothing replaced, nothing orphaned", async () => {
    const client = new FixtureClient();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const real = client.openProject.bind(client);
    client.openProject = async (id) => {
      await gate;
      return real(id);
    };
    const create = vi.spyOn(client, "createProject");
    const store = createEditorStore(client);
    const opening = store.getState().openProject("p-walkthrough");
    await expect(store.getState().createProject("Ctrl N", "~/Tomada")).rejects.toThrow(/still opening/);
    expect(create).not.toHaveBeenCalled();
    release();
    await opening;
    expect(store.getState().project!.name).toBe("First walkthrough");
    expect(store.getState().busy).toBeNull();
  });

  it("a new project holds busy while it is made, so an open asked meanwhile is ignored", async () => {
    const client = new FixtureClient();
    let release!: () => void;
    const gate = new Promise<void>((r) => (release = r));
    const real = client.createProject.bind(client);
    client.createProject = async (req) => {
      await gate;
      return real(req);
    };
    const open = vi.spyOn(client, "openProject");
    const store = createEditorStore(client);
    const creating = store.getState().createProject("Fresh", "~/Tomada");
    expect(store.getState().busy).toBe("Creating project…");
    await store.getState().openProject("p-walkthrough");
    expect(open).not.toHaveBeenCalled();
    release();
    await creating;
    expect(store.getState().project!.name).toBe("Fresh");
    expect(store.getState().busy).toBeNull();
  });

  it("shows the Media panel when arriving with rejections", async () => {
    const store = createEditorStore(rejectingClient(), { railTool: "effects" });
    await store.getState().createFromFiles([new File(["x"], "clip.mp4", { type: "video/mp4" })]);
    expect(store.getState().railTool).toBe("media");
  });

  it("the Launch teaser demo recent opens", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-launch");
    expect(store.getState().homeError).toBeNull();
    expect(store.getState().project!.name).toBe("Launch teaser");
  });

  it("a created project doesn't show imported media twice", async () => {
    const client = new FixtureClient();
    const store = createEditorStore(client);
    await store.getState().createProject("Fresh", "~/Tomada");
    const project = store.getState().project!;
    // The store's project must not be the adapter's live object.
    (project.media as unknown[]).push("marker");
    const reopened = await client.openProject(project.id);
    expect(reopened.media).toHaveLength(0);
  });

  it("undo reconciles selection, playhead and history flags", async () => {
    const store = await opened();
    const s = store.getState;
    await s().edit({ type: "insert", id: "x9", clip: { trackId: "t-v1", assetId: "m-harbor", start: 960, sourceIn: 0, duration: 300 } }, "Added");
    s().selectClips(["x9"]);
    s().seek(1200);
    expect(s().frame).toBe(1200);
    await s().undo();
    expect(s().selectedClipIds).toEqual([]);
    expect(s().frame).toBe(960);
    expect(s().canUndo).toBe(false);
    expect(s().canRedo).toBe(true);
  });

  it("picking blocks undo, redo and starting playback", async () => {
    const store = await opened();
    const s = store.getState;
    await s().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted");
    s().startPick();
    expect(await s().undo()).toBe(false);
    s().setPlaying(true);
    expect(s().project!.sequence.clips.some((c) => c.id === "c-street")).toBe(false);
    expect(s().playing).toBe(false);
  });

  it("picking blocks redo", async () => {
    const store = await opened();
    const s = store.getState;
    await s().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted");
    expect(await s().undo()).toBe(true);
    s().startPick();
    expect(await s().redo()).toBe(false);
    expect(s().project!.sequence.clips.some((c) => c.id === "c-street")).toBe(true);
    expect(s().canRedo).toBe(true);
  });
});

describe("engine honesty: unsupported edits and refusals", () => {
  async function withClient(patch: (c: FixtureClient) => void) {
    const client = new FixtureClient();
    patch(client);
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    return { store, client };
  }

  it("refuses an unsupported edit with the client's reason and never calls it", async () => {
    let called = false;
    const { store } = await withClient((c) => {
      c.unsupported = (cap) => (cap === "split" ? "Split isn’t available with the engine yet." : null);
      const real = c.applyEdit.bind(c);
      c.applyEdit = async (id, op) => {
        called = true;
        return real(id, op);
      };
    });
    await store.getState().edit({ type: "batch", ops: [{ type: "split", clipIds: ["c-street"], at: 30 }] }, "Split");
    expect(called).toBe(false);
    expect(store.getState().toast).toMatchObject({ text: "Split isn’t available with the engine yet.", undoable: false });
  });

  it("on a stale revision shows the latest version and says the change wasn't applied", async () => {
    const { store, client } = await withClient(() => {});
    // Someone else deletes street.mov, then our edit is refused as stale.
    await client.applyEdit("p-walkthrough", { type: "delete", clipIds: ["c-street"] });
    client.applyEdit = async () => {
      throw Object.assign(new Error("stale"), { code: "stale_revision" });
    };
    store.getState().selectClips(["c-street"]);
    await store.getState().edit({ type: "move", clipIds: ["c-beach"], delta: 30 }, "Moved");
    expect(store.getState().project!.sequence.clips.some((c) => c.id === "c-street")).toBe(false);
    expect(store.getState().selectedClipIds).toEqual([]);
    expect(store.getState().canUndo).toBe(true);
    expect(store.getState().toast?.text).toMatch(/changed elsewhere/);
  });

  it("on a stale revision reads the history flags after the fresh project, not before", async () => {
    const { store, client } = await withClient(() => {});
    // The engine client's flags come from its last project read: until openProject resolves they are the old ones.
    let opened = false;
    const open = client.openProject.bind(client);
    client.openProject = async (id) => {
      await new Promise((r) => setTimeout(r, 5));
      opened = true;
      return open(id);
    };
    client.historyState = async () => (opened ? { canUndo: true, canRedo: false, undoLabel: "Theirs" } : { canUndo: false, canRedo: false });
    client.applyEdit = async () => {
      throw Object.assign(new Error("stale"), { code: "stale_revision" });
    };
    await store.getState().edit({ type: "move", clipIds: ["c-beach"], delta: 30 }, "Moved");
    expect(store.getState()).toMatchObject({ canUndo: true, undoLabel: "Theirs" });
  });

  it("says what the engine said when it refuses an edit", async () => {
    const { store } = await withClient((c) => {
      c.applyEdit = async () => {
        throw Object.assign(new Error("Track 2 already has c-9 there."), { code: "invalid_op" });
      };
    });
    await store.getState().edit({ type: "move", clipIds: ["c-beach"], delta: 30 }, "Moved");
    expect(store.getState().toast).toMatchObject({ text: "Track 2 already has c-9 there.", undoable: false });
  });

  it("redo is not attempted when the client can't redo", async () => {
    let called = false;
    const { store } = await withClient((c) => {
      c.unsupported = (cap) => (cap === "redo" ? "No redo with the engine yet." : null);
      c.redo = async () => {
        called = true;
        return null;
      };
    });
    expect(await store.getState().redo()).toBe(false);
    expect(called).toBe(false);
  });
});

describe("project settings (23)", () => {
  it("renames, resizes and retimes the open project, keeping the playhead at the same time", async () => {
    const store = await opened();
    store.getState().seek(60);
    await store.getState().saveSettings({ title: "Renamed", width: 1080, height: 1920, rate: "60" });
    const p = store.getState().project!;
    expect(p.name).toBe("Renamed");
    expect(p.sequence).toMatchObject({ fps: 60, frame: { width: 1080, height: 1920 } });
    expect(store.getState().frame).toBe(120);
  });

  it("recounts asset durations in frames of the new rate, and back on undo and redo", async () => {
    const store = await opened();
    const before = new Map(store.getState().project!.media.map((m) => [m.id, m.duration]));
    const doubled = new Map([...before].map(([id, d]) => [id, d * 2]));
    const durations = () => new Map(store.getState().project!.media.map((m) => [m.id, m.duration]));
    await store.getState().saveSettings({ rate: "60" });
    expect(durations()).toEqual(doubled);
    await store.getState().undo();
    expect(durations()).toEqual(before);
    await store.getState().redo();
    expect(durations()).toEqual(doubled);
  });

  it("a save that changes nothing adds no step and no undoable toast", async () => {
    const store = await opened();
    store.getState().selectClips([store.getState().project!.sequence.clips[0]!.id]);
    const { canUndo, toast } = store.getState();
    await store.getState().saveSettings({});
    expect(store.getState().canUndo).toBe(canUndo);
    expect(store.getState().toast).toBe(toast);
  });

  it("names a clip too short for a new rate", async () => {
    const store = await opened();
    const p = store.getState().project!;
    const c = p.sequence.clips[0]!;
    const asset = p.media.find((a) => a.id === c.assetId)!;
    const ref = p.sequence.tracks.find((t) => t.id === c.trackId)!.ref;
    expect(settingsRefusal(p, `clip "${c.id}" is 0.01 s long and would hold no frame; lengthen or remove it first`)).toBe(`${asset.name} on ${ref} is too short to hold a frame at that rate. Lengthen or remove it first.`);
    expect(settingsRefusal(p, `clip "gone" is 0.0001 s long and would hold no sample; lengthen or remove it first`)).toBe("A clip is too short to hold a sound sample at that rate. Lengthen or remove it first.");
    expect(settingsRefusal(p, "something else")).toBeNull();
  });
});
