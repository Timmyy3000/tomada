import type { Capability, ExportResult } from "../../adapter/client";
import { exportFileName } from "../../adapter/engine/engineClient";
import { EngineError } from "../../adapter/engine/mcp";
import { FixtureClient } from "../../adapter/fixtureClient";
import { createEditorStore } from "../store";

/** The fixture client, but able to export the way the engine client does. */
class ExportingClient extends FixtureClient {
  render: (id: string) => Promise<ExportResult> = async () => ({
    path: "C:\\ws\\exports\\Walkthrough.mp4",
    fileName: "Walkthrough.mp4",
    relativePath: "exports/Walkthrough.mp4",
    frames: 300,
    seconds: 10,
    width: 1920,
    height: 1080,
    elapsedMs: 4000,
    warnings: [],
  });
  override unsupported(cap: Capability) {
    return cap === "export" ? null : super.unsupported(cap);
  }
  override readonly backgroundExport: boolean = false;
  override exportVideo(id: string, _options?: { signal?: AbortSignal }) {
    return this.render(id);
  }
}

/** Exports in an engine of its own: edits go on, and the signal cancels it. */
class BackgroundClient extends ExportingClient {
  override readonly backgroundExport = true;
  signal: AbortSignal | undefined;
  override exportVideo(_id: string, options?: { signal?: AbortSignal }) {
    this.signal = options?.signal;
    return new Promise<never>((_, reject) =>
      options?.signal?.addEventListener("abort", () => reject(new EngineError("cancelled", "Export cancelled. Nothing was saved."))),
    );
  }
}

async function setup(client = new ExportingClient()) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  return { store, client };
}

describe("Export (engine mode)", () => {
  it("says where the file went, and is busy only while rendering", async () => {
    const { store } = await setup();
    const run = store.getState().exportVideo();
    expect(store.getState().exporting).toBe(true);
    expect(store.getState().toast?.text).toMatch(/^Exporting .*Edits wait until it’s done\.$/);
    // The progress notice can't be dismissed mid-render.
    store.getState().dismissToast();
    expect(store.getState().toast).not.toBeNull();
    expect(await run).toMatchObject({ fileName: "Walkthrough.mp4" });
    expect(store.getState().exporting).toBe(false);
    expect(store.getState().toast).toMatchObject({ text: "Exported Walkthrough.mp4.", detail: expect.stringMatching(/^C:\\ws\\exports\\Walkthrough\.mp4\n\n1920×1080/) });
  });

  it("in an engine of its own, says editing goes on and offers Cancel, which saves nothing", async () => {
    const client = new BackgroundClient();
    const { store } = await setup(client);
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const run = store.getState().exportVideo();
    expect(store.getState().toast).toMatchObject({ text: "Later edits won’t be included.", cancellable: true });
    expect(client.signal?.aborted).toBe(false);
    store.getState().cancelExport();
    expect(client.signal?.aborted).toBe(true);
    expect(await run).toBeNull();
    expect(store.getState().exporting).toBe(false);
    expect(store.getState().toast?.text).toBe("Export cancelled. Nothing was saved.");
    expect(store.getState().toast?.cancellable).toBeUndefined();
  });

  it("keeps Cancel: an edit's status during the export gives way to the export's again", async () => {
    const client = new BackgroundClient();
    const { store } = await setup(client);
    vi.spyOn(console, "warn").mockImplementation(() => {});
    const run = store.getState().exportVideo();
    const progress = store.getState().toast!;
    store.getState().notify("Moved product.mp4.");
    expect(store.getState().toast?.text).toBe("Moved product.mp4.");
    // The edit's status fades (ActionStatus calls dismissToast): the export's comes back, same start, with Cancel.
    store.getState().dismissToast();
    expect(store.getState().toast).toBe(progress);
    expect(store.getState().toast).toMatchObject({ cancellable: true, startedAt: progress.startedAt });
    store.getState().cancelExport();
    await run;
    store.getState().dismissToast();
    expect(store.getState().toast).toBeNull();
  });

  it("shows a refusal the app wrote (a missing original) as it is: no \"Couldn't export.\" prefix, no engine Details", async () => {
    const client = new ExportingClient();
    const said = "a.mp4 is missing, so it can’t be exported. Put it back at C:\\ws\\media\\a.mp4, or import it again from its new place.";
    client.render = async () => {
      throw EngineError.own("media", said);
    };
    const { store } = await setup(client);
    vi.spyOn(console, "warn").mockImplementation(() => {});
    expect(await store.getState().exportVideo()).toBeNull();
    expect(store.getState().toast?.text).toBe(said);
    expect(store.getState().toast?.detail).toBeUndefined();
  });

  it("in an engine of its own, an export engine that ends doesn't send the user to Restart engine", async () => {
    const client = new BackgroundClient();
    client.exportVideo = async () => {
      throw new EngineError("engine_exited", "The engine stopped (exit code 1).");
    };
    const { store } = await setup(client);
    vi.spyOn(console, "warn").mockImplementation(() => {});
    expect(await store.getState().exportVideo()).toBeNull();
    expect(store.getState().toast?.text).toBe("The export stopped before it finished. Nothing was saved. Export again to try once more.");
  });

  it("in an engine of its own, says a timed-out export was stopped, not that it may still finish", async () => {
    const client = new BackgroundClient();
    client.exportVideo = async () => {
      throw new EngineError("timeout", "The export took too long and was stopped. Nothing was saved.");
    };
    const { store } = await setup(client);
    vi.spyOn(console, "warn").mockImplementation(() => {});
    expect(await store.getState().exportVideo()).toBeNull();
    expect(store.getState().toast?.text).toBe("The export took too long and was stopped. Nothing was saved.");
  });

  it("starts one export at a time", async () => {
    const { store, client } = await setup();
    const render = vi.spyOn(client, "render");
    const first = store.getState().exportVideo();
    expect(await store.getState().exportVideo()).toBeNull();
    await first;
    expect(render).toHaveBeenCalledTimes(1);
  });

  it("puts a refusal in plain words and frees the button", async () => {
    const client = new ExportingClient();
    client.render = async () => {
      throw new EngineError("invalid_request", "There’s nothing on the timeline to export yet.");
    };
    const { store } = await setup(client);
    vi.spyOn(console, "warn").mockImplementation(() => {});
    expect(await store.getState().exportVideo()).toBeNull();
    expect(store.getState().exporting).toBe(false);
    expect(store.getState().toast?.text).toBe("Couldn’t export. There’s nothing on the timeline to export yet.");
  });

  it.each([
    ["render", "Couldn’t export. Tomada couldn’t render part of the video."],
    ["timeout", "The export is taking too long. It may still finish, so check the exports folder before exporting again."],
  ] as const)("words a failed render_range (%s) as an export, with the engine's text in Details", async (code, text) => {
    const client = new ExportingClient();
    client.render = async () => {
      throw new EngineError(code, "decoder gave up at frame 212");
    };
    const { store } = await setup(client);
    vi.spyOn(console, "warn").mockImplementation(() => {});
    expect(await store.getState().exportVideo()).toBeNull();
    expect(store.getState().toast).toMatchObject({ text, detail: "decoder gave up at frame 212" });
  });

  it("runs a demo export that says it wrote no file (20)", async () => {
    const { store } = await setup(new FixtureClient({ exportTick: 1 }) as ExportingClient);
    const r = await store.getState().exportVideo();
    expect(r).toMatchObject({ fileName: "First walkthrough.mp4", warnings: ["Demo mode writes no file."] });
    expect(store.getState().toast?.detail).toContain("Demo mode writes no file.");
  });
});

describe("export file names", () => {
  it.each([
    ["First cut.toma", "First cut.mp4"],
    ["cuts/Launch.TOMA", "Launch.mp4"],
    ['a:b*c?"d.toma', "a_b_c__d.mp4"],
    ["con.toma", "_con.mp4"],
    ["trailing. .toma", "trailing.mp4"],
    [".toma", "Export.mp4"],
  ])("%s -> %s", (id, name) => expect(exportFileName(id)).toBe(name));
});
