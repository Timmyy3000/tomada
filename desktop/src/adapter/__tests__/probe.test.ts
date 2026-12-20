import { afterEach, describe, expect, it, vi } from "vitest";
import { probeFile } from "../probe";

afterEach(() => vi.restoreAllMocks());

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
    await expect(pending).rejects.toThrow("Its length can't be read");
  });
});
