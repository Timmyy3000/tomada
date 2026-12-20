import { beforeEach, describe, expect, it, vi } from "vitest";

/** A tiny in-memory file system standing in for @tauri-apps/plugin-fs. */
const fake = vi.hoisted(() => ({
  files: new Map<string, Uint8Array>(),
  dirs: new Set<string>(),
  copies: [] as [string, string][],
  dialog: null as unknown,
  /** When set, copies wait for it; `live`/`peak` count copies in flight. */
  copyGate: null as Promise<void> | null,
  live: 0,
  peak: 0,
}));

const norm = (p: string) => p.replace(/\\/g, "/");

vi.mock("@tauri-apps/plugin-fs", () => ({
  exists: async (p: string) => fake.files.has(norm(p)) || fake.dirs.has(norm(p)),
  mkdir: async (p: string) => void fake.dirs.add(norm(p)),
  copyFile: async (from: string, to: string) => {
    const data = fake.files.get(norm(from));
    if (!data) throw new Error(`no such file ${from}`);
    fake.peak = Math.max(fake.peak, ++fake.live);
    if (fake.copyGate) await fake.copyGate;
    fake.live--;
    if (fake.files.has(norm(to))) throw new Error(`test: would overwrite ${to}`);
    fake.files.set(norm(to), data);
    fake.copies.push([norm(from), norm(to)]);
  },
  stat: async (p: string) => {
    const data = fake.files.get(norm(p));
    if (!data) throw new Error(`no such file ${p}`);
    return { isFile: true, size: data.length };
  },
  open: async (p: string) => {
    const data = fake.files.get(norm(p))!;
    let pos = 0;
    return {
      // Short reads on purpose: at most 3 bytes per call.
      read: async (buf: Uint8Array) => {
        const n = Math.min(3, buf.length, data.length - pos);
        if (n <= 0) return null;
        buf.set(data.subarray(pos, pos + n));
        pos += n;
        return n;
      },
      close: async () => {},
    };
  },
  readDir: async () => [
    { name: "b.toma", isFile: true, isDirectory: false, isSymlink: false },
    { name: "A.TOMA", isFile: true, isDirectory: false, isSymlink: false },
    { name: "media", isFile: false, isDirectory: true, isSymlink: false },
    { name: "notes.txt", isFile: true, isDirectory: false, isSymlink: false },
    { name: "dir.toma", isFile: false, isDirectory: true, isSymlink: false },
  ],
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({ open: async () => fake.dialog }));
vi.mock("@tauri-apps/api/path", () => ({ documentDir: async () => "C:\\Users\\me\\Documents" }));
vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => false,
  convertFileSrc: (p: string) => `asset://localhost/${encodeURIComponent(p)}`,
}));

const host = await import("../host");

const bytes = (s: string) => new TextEncoder().encode(s);
const ROOT = "C:\\Users\\me\\Documents\\Tomada Test";

beforeEach(() => {
  fake.files.clear();
  fake.dirs.clear();
  fake.copies = [];
  fake.dialog = null;
  fake.copyGate = null;
  fake.live = 0;
  fake.peak = 0;
  localStorage.clear();
});

describe("ensureInWorkspace", () => {
  it("uses a file already inside the workspace where it is", async () => {
    expect(await host.ensureInWorkspace(ROOT, `${ROOT}\\shots\\a.mp4`)).toBe("shots/a.mp4");
    expect(await host.ensureInWorkspace(`\\\\?\\${ROOT}`, "c:/users/me/documents/tomada test/a.mp4")).toBe("a.mp4");
    expect(fake.copies).toEqual([]);
  });

  it("copies an outside file into media/, creating the folder", async () => {
    fake.files.set("D:/shoot/clip.mp4", bytes("abcdefgh"));
    expect(await host.ensureInWorkspace(ROOT, "D:\\shoot\\clip.mp4")).toBe("media/clip.mp4");
    expect(fake.dirs.has(norm(`${ROOT}\\media`))).toBe(true);
    expect(fake.copies).toEqual([["D:/shoot/clip.mp4", norm(`${ROOT}\\media\\clip.mp4`)]]);
  });

  it("reuses an identical file and never overwrites a different one", async () => {
    fake.files.set("D:/shoot/clip.mp4", bytes("abcdefgh"));
    fake.files.set("E:/other/clip.mp4", bytes("abcdefgX"));
    fake.files.set("F:/third/clip.mp4", bytes("short"));
    expect(await host.ensureInWorkspace(ROOT, "D:\\shoot\\clip.mp4")).toBe("media/clip.mp4");
    expect(await host.ensureInWorkspace(ROOT, "D:\\shoot\\clip.mp4")).toBe("media/clip.mp4");
    expect(await host.ensureInWorkspace(ROOT, "E:\\other\\clip.mp4")).toBe("media/clip-1.mp4");
    expect(await host.ensureInWorkspace(ROOT, "F:\\third\\clip.mp4")).toBe("media/clip-2.mp4");
    expect(fake.copies).toHaveLength(3);
  });

  it("copies different files in parallel", async () => {
    let open!: () => void;
    fake.copyGate = new Promise((r) => (open = r));
    for (const n of ["a", "b", "c"]) fake.files.set(`D:/in/${n}.mp4`, bytes(n));
    const all = Promise.all(["a", "b", "c"].map((n) => host.ensureInWorkspace(ROOT, `D:\\in\\${n}.mp4`)));
    await vi.waitFor(() => expect(fake.live).toBe(3));
    open();
    expect(await all).toEqual(["media/a.mp4", "media/b.mp4", "media/c.mp4"]);
    expect(fake.peak).toBe(3);
  });

  it("copies the same file picked twice at once only once", async () => {
    let open!: () => void;
    fake.copyGate = new Promise((r) => (open = r));
    fake.files.set("D:/in/a.mp4", bytes("same"));
    const both = Promise.all([host.ensureInWorkspace(ROOT, "D:\\in\\a.mp4"), host.ensureInWorkspace(ROOT, "D:\\in\\a.mp4")]);
    await vi.waitFor(() => expect(fake.live).toBe(1));
    open();
    expect(await both).toEqual(["media/a.mp4", "media/a.mp4"]);
    expect(fake.copies).toHaveLength(1);
  });

  it("never lets concurrent imports pick the same name", async () => {
    fake.files.set("D:/a/clip.mp4", bytes("one"));
    fake.files.set("D:/b/clip.mp4", bytes("two"));
    const got = await Promise.all([
      host.ensureInWorkspace(ROOT, "D:\\a\\clip.mp4"),
      host.ensureInWorkspace(ROOT, "D:\\b\\clip.mp4"),
    ]);
    expect(got).toEqual(["media/clip.mp4", "media/clip-1.mp4"]);
  });

  it("keeps working after a failed import", async () => {
    await expect(host.ensureInWorkspace(ROOT, "D:\\missing.mp4")).rejects.toThrow(/no such file/);
    fake.files.set("D:/ok.mp4", bytes("ok"));
    expect(await host.ensureInWorkspace(ROOT, "D:\\ok.mp4")).toBe("media/ok.mp4");
  });
});

describe("workspace and dialogs", () => {
  it("defaults to Documents/Tomada Test", async () => {
    expect(await host.defaultWorkspace()).toBe(ROOT);
  });

  it("lists top-level .toma files only, sorted", async () => {
    expect(await host.listProjects(ROOT)).toEqual(["A.TOMA", "b.toma"]);
  });

  it("remembers a picked workspace and handles cancel", async () => {
    fake.dialog = "D:\\Work";
    expect(await host.pickWorkspace()).toBe("D:\\Work");
    expect(host.lastWorkspace()).toBe("D:\\Work");
    fake.dialog = null;
    expect(await host.pickWorkspace()).toBeNull();
    expect(host.lastWorkspace()).toBe("D:\\Work");
  });

  it("normalises picked media to an array", async () => {
    fake.dialog = ["D:\\a.mp4"];
    expect(await host.pickMedia()).toEqual(["D:\\a.mp4"]);
    fake.dialog = null;
    expect(await host.pickMedia()).toEqual([]);
  });

  it("survives broken storage", () => {
    const spy = vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("denied");
    });
    expect(host.lastWorkspace()).toBeNull();
    spy.mockRestore();
  });
});

describe("fileUrl", () => {
  it("strips the verbatim prefix before convertFileSrc", () => {
    expect(host.fileUrl("\\\\?\\C:\\W\\a.mp4")).toBe(`asset://localhost/${encodeURIComponent("C:\\W\\a.mp4")}`);
    expect(host.fileUrl("\\\\?\\UNC\\srv\\s\\a.mp4")).toBe(`asset://localhost/${encodeURIComponent("\\\\srv\\s\\a.mp4")}`);
  });

  it("resolves engine-relative paths inside the root only", () => {
    expect(host.resolveInWorkspace(ROOT, "media/a.mp4")).toBe(`${ROOT}\\media\\a.mp4`);
    expect(() => host.resolveInWorkspace(ROOT, "../a.mp4")).toThrow();
  });
});
