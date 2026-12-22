import { afterEach, describe, expect, it, vi } from "vitest";
import { demoProject } from "../fixtures";
import { detectAudio, isoHasAudio, probeFile } from "../probe";
import { insertOps } from "../../features/timeline/editMath";
import { nodeModule } from "../engine/__tests__/nodeTransport";

afterEach(() => vi.restoreAllMocks());

/** Tiny real files made with ffmpeg: 1 s 64x36 H.264, with and without AAC. sound.mp4 keeps its index at the end. */
async function fixture(name: string): Promise<File> {
  const fs = await nodeModule<{ readFileSync(p: string): Uint8Array<ArrayBuffer> }>("node:fs");
  const proc = (globalThis as unknown as { process: { cwd(): string } }).process;
  const bytes = fs.readFileSync(`${proc.cwd()}/src/adapter/__tests__/fixtures/${name}`);
  return new File([bytes], name, { type: name.endsWith(".mov") ? "video/quicktime" : "video/mp4" });
}

/** Runs probeFile with jsdom's media element answering as a 1 s video. */
function probeWithMetadata(file: File) {
  URL.createObjectURL ??= () => "blob:x";
  vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:x");
  const real = document.createElement.bind(document);
  let made: HTMLMediaElement | undefined;
  vi.spyOn(document, "createElement").mockImplementation((tag: string) => {
    const el = real(tag);
    if (tag === "video") made = el as HTMLMediaElement;
    return el;
  });
  const pending = probeFile(file, 30, "m1");
  Object.defineProperty(made!, "duration", { configurable: true, value: 1 });
  made!.onloadedmetadata!(new Event("loadedmetadata"));
  return pending;
}

describe("probeFile", () => {
  it("rejects a file whose length reads as Infinity", async () => {
    URL.createObjectURL ??= () => "blob:x";
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:x");
    const real = document.createElement.bind(document);
    let made: HTMLMediaElement | undefined;
    vi.spyOn(document, "createElement").mockImplementation((tag: string) => {
      const el = real(tag);
      if (tag === "video") made = el as HTMLMediaElement;
      return el;
    });
    const pending = probeFile(new File(["x"], "screen.webm", { type: "video/webm" }), 30, "m1");
    Object.defineProperty(made!, "duration", { configurable: true, value: Infinity });
    made!.onloadedmetadata!(new Event("loadedmetadata"));
    await expect(pending).rejects.toThrow("Its length can’t be read");
  });

  it("finds no sound in a silent H.264 file, so inserting it adds no sound clip", async () => {
    const asset = await probeWithMetadata(await fixture("silent.mp4"));
    expect(asset.hasAudio).toBe(false);
    const plan = insertOps(demoProject().sequence, asset, 0, 0, asset.duration, "new");
    if (!plan.ok) throw new Error(plan.reason);
    expect(plan.clipIds).toHaveLength(1);
    expect(JSON.stringify(plan.op)).not.toContain('"sound"');
  });

  it("keeps the linked sound clip of an H.264/AAC file", async () => {
    const asset = await probeWithMetadata(await fixture("sound.mp4"));
    expect(asset.hasAudio).toBe(true);
    const plan = insertOps(demoProject().sequence, asset, 0, 0, asset.duration, "new");
    if (!plan.ok) throw new Error(plan.reason);
    expect(plan.clipIds).toHaveLength(2);
  });
});

describe("detectAudio", () => {
  it("reads MP4 and MOV track indexes, at the start or the end of the file", async () => {
    expect(await detectAudio(await fixture("silent.mp4"))).toBe(false);
    expect(await detectAudio(await fixture("sound.mp4"))).toBe(true);
    expect(await detectAudio(await fixture("sound.mov"))).toBe(true);
  });

  it("isn't fooled by files that aren't MP4 or MOV", async () => {
    const bytes = new TextEncoder().encode("\x1aE\xdf\xa3 not an mp4 at all");
    expect(await isoHasAudio(async (o, n) => bytes.slice(o, o + n), bytes.length)).toBeNull();
  });
});
