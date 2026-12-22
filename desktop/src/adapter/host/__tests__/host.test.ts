import { beforeEach, describe, expect, it, vi } from "vitest";

/** A tiny in-memory file system standing in for @tauri-apps/plugin-fs. */
const fake = vi.hoisted(() => ({
  files: new Map<string, Uint8Array>(),
  dirs: new Set<string>(),
  copies: [] as [string, string][],
  asked: [] as string[][],
  dialog: null as unknown,
}));

const norm = (p: string) => p.replace(/\\/g, "/");

vi.mock("@tauri-apps/plugin-fs", () => ({
  exists: async (p: string) => fake.files.has(norm(p)) || fake.dirs.has(norm(p)),
  mkdir: async (p: string) => {
    if ([...fake.files.keys()].some((f) => norm(p).startsWith(`${f}/`))) throw new Error("The system cannot find the path specified. (os error 3)");
    fake.dirs.add(norm(p));
  },
  copyFile: async (from: string, to: string) => {
    const data = fake.files.get(norm(from));
    if (!data) throw new Error(`no such file ${from}`);
    if (fake.files.has(norm(to))) throw new Error(`test: would overwrite ${to}`);
    fake.files.set(norm(to), data);
    fake.copies.push([norm(from), norm(to)]);
  },
  stat: async (p: string) => {
    const data = fake.files.get(norm(p));
    if (!data) throw new Error(`no such file ${p}`);
    return { isFile: true, isDirectory: false, size: data.length };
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
  invoke: async (cmd: string, args: { paths: string[] }) => {
    if (cmd !== "files_on_disk") throw new Error(`no ${cmd} here`);
    fake.asked.push(args.paths);
    return args.paths.map((p) => fake.files.get(norm(p))?.length ?? false);
  },
  convertFileSrc: (p: string) => `asset://localhost/${encodeURIComponent(p)}`,
}));

const host = await import("../host");

const bytes = (s: string) => new TextEncoder().encode(s);
const ROOT = "C:\\Users\\me\\Documents\\Tomada";

beforeEach(() => {
  fake.files.clear();
  fake.dirs.clear();
  fake.copies = [];
  fake.dialog = null;
  localStorage.clear();
});

describe("fileOnDisk", () => {
  it("asks about a project's files in one call, and answers each its own", async () => {
    fake.files.set("C:/w/a.mp4", bytes("a"));
    expect(await Promise.all(["C:\\w\\a.mp4", "C:\\w\\gone.mp4"].map(host.fileOnDisk))).toEqual([1, false]);
    expect(await host.fileOnDisk("C:\\w\\gone.mp4")).toBe(false);
    expect(fake.asked).toEqual([["C:\\w\\a.mp4", "C:\\w\\gone.mp4"], ["C:\\w\\gone.mp4"]]);
  });
});

describe("ensureInWorkspace", () => {
  it("uses a file already inside the workspace where it is", async () => {
    expect(await host.ensureInWorkspace(ROOT, `${ROOT}\\shots\\a.mp4`)).toBe("shots/a.mp4");
    expect(await host.ensureInWorkspace(`\\\\?\\${ROOT}`, "c:/users/me/documents/tomada/a.mp4")).toBe("a.mp4");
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

  it("runs concurrent imports one at a time so names don't collide", async () => {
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
  it("defaults to Documents/Tomada, and makes it when it's missing", async () => {
    expect(await host.defaultWorkspace()).toBe(ROOT);
    await host.ensureWorkspace(ROOT);
    expect(fake.dirs).toContain("C:/Users/me/Documents/Tomada/media");
  });

  it("says plainly when a file has the workspace's name", async () => {
    fake.files.set("C:/Users/me/Documents/Tomada", bytes("x"));
    await expect(host.ensureWorkspace(ROOT)).rejects.toThrow(`Tomada keeps your projects in a folder called Tomada, but a file has that name: ${ROOT}. Rename or move the file, then start Tomada again.`);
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
