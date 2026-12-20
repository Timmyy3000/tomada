import { describe, expect, it, vi } from "vitest";
import { startClient } from "..";
import { DesktopEngineClient, startDesktopEngine } from "../desktop";
import type { Host } from "../host/host";
import { FakeTransport, initResult } from "../engine/__tests__/fakeTransport";

const ROOT = "/home/ana/Tomada Test";

function fakeHost(over: Partial<Host> = {}): Host {
  return {
    isTauri: () => true,
    defaultWorkspace: async () => ROOT,
    ensureWorkspace: vi.fn(async () => {}),
    pickWorkspace: async () => null,
    pickMedia: async () => [],
    listProjects: async () => [],
    ensureInWorkspace: async (_root, abs) => `media/${abs.split("/").pop()}`,
    resolveInWorkspace: (root, rel) => `${root}/${rel}`,
    fileUrl: (abs) => `asset://${abs}`,
    lastWorkspace: () => null,
    rememberWorkspace: vi.fn(),
    ...over,
  };
}

function engine(contract = "0.10.0") {
  const t = new FakeTransport();
  t.responder = (m) => (m.method === "initialize" ? initResult(m.id!, contract) : undefined);
  return t;
}

describe("startClient", () => {
  it("uses the demo client outside the desktop app", async () => {
    expect((await startClient(() => false)).mode).toBe("demo");
  });
});

describe("startDesktopEngine", () => {
  it("starts the engine in the remembered workspace and checks its contract", async () => {
    const os = fakeHost({ lastWorkspace: () => "/data/My Work" });
    const spawn = vi.fn(async () => engine());
    const client = await startDesktopEngine(os, spawn, undefined);
    expect(client.mode).toBe("engine");
    expect(spawn).toHaveBeenCalledWith("/data/My Work");
    expect(os.ensureWorkspace).toHaveBeenCalledWith("/data/My Work");
    expect(os.rememberWorkspace).toHaveBeenCalledWith("/data/My Work");
  });

  it("uses a workspace given at launch over the remembered one", async () => {
    const spawn = vi.fn(async () => engine());
    await startDesktopEngine(fakeHost({ lastWorkspace: () => "/data/My Work" }), spawn, "/data/Launch");
    expect(spawn).toHaveBeenCalledWith("/data/Launch");
  });

  it("falls back to the default workspace the first time", async () => {
    const spawn = vi.fn(async () => engine());
    await startDesktopEngine(fakeHost(), spawn, undefined);
    expect(spawn).toHaveBeenCalledWith(ROOT);
  });

  it("stops the engine and explains when its contract doesn't match the pin", async () => {
    const t = engine("0.9.0");
    await expect(startDesktopEngine(fakeHost(), async () => t, undefined)).rejects.toThrow(/needs engine contract 0\.10\.0.*reports 0\.9\.0/);
    expect(t.closed).toBe(true);
  });

  it("explains when the engine can't be spawned", async () => {
    await expect(
      startDesktopEngine(
        fakeHost(),
        async () => {
          throw new Error("Tomada's engine is missing from this build.");
        },
        undefined,
      ),
    ).rejects.toThrow(/missing from this build/);
  });
});

describe("DesktopEngineClient", () => {
  it("imports picked files by their path inside the workspace, copying outside ones in", async () => {
    const os = fakeHost({
      pickMedia: async () => ["/Users/ana/Desktop/a.mp4", "/Users/ana/Desktop/b.mov"],
      ensureInWorkspace: async (_root, abs) => {
        if (abs.endsWith("b.mov")) throw new Error("disk full");
        return "media/a.mp4";
      },
    });
    const client = new DesktopEngineClient(engine(), ROOT, os);
    const importPaths = vi.spyOn(client, "importPaths").mockResolvedValue({ imported: [], rejected: [] });
    const r = await client.pickAndImport("p.toma");
    expect(importPaths).toHaveBeenCalledWith("p.toma", [`${ROOT}/media/a.mp4`]);
    expect(r!.rejected).toEqual([{ name: "b.mov", reason: "Couldn't copy it into the workspace: disk full" }]);
  });

  it("returns null when the dialog is cancelled", async () => {
    const client = new DesktopEngineClient(engine(), ROOT, fakeHost());
    expect(await client.pickAndImport("p.toma")).toBeNull();
  });

  it("lists saved projects from the workspace after this session's recents", async () => {
    const os = fakeHost({ listProjects: async () => ["Launch cut.toma"] });
    const client = new DesktopEngineClient(engine(), ROOT, os);
    const recents = await client.listRecents();
    expect(recents).toEqual([expect.objectContaining({ id: "Launch cut.toma", name: "Launch cut", path: `${ROOT}/Launch cut.toma`, openedAt: 0, fps: 0 })]);
  });

  it("still lists this session's recents when the workspace can't be read", async () => {
    const client = new DesktopEngineClient(engine(), ROOT, fakeHost({ listProjects: async () => Promise.reject(new Error("denied")) }));
    expect(await client.listRecents()).toEqual([]);
  });
});

describe("engine contract", () => {
  it("is the one in engine-pin.json, so a pin bump can't drift from the client", async () => {
    const { ENGINE_CONTRACT } = await import("../engine/engineClient");
    const { ENGINE_PIN } = await import("../host/engineVersion");
    expect(ENGINE_CONTRACT).toBe(ENGINE_PIN.contractVersion);
  });
});
