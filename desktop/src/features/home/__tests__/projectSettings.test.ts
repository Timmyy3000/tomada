import { describe, expect, it } from "vitest";
import { aspectText, draftOf, formatTarget, newSettings, parseTarget, patchOf, validate } from "../projectSettings";

describe("project settings (23)", () => {
  it("names the aspect", () => {
    expect(aspectText(1920, 1080)).toBe("16:9 · Landscape");
    expect(aspectText(1080, 1920)).toBe("9:16 · Portrait");
    expect(aspectText(1080, 1080)).toBe("1:1 · Square");
    expect(aspectText(1999, 1000)).toBe("2:1 · Landscape");
  });

  it("reads and writes a target", () => {
    expect(parseTarget("")).toBeNull();
    expect(parseTarget("01:30")).toBe(90);
    expect(parseTarget("1:00:00")).toBe(3600);
    expect(parseTarget("75")).toBe(75);
    expect(parseTarget("1:75")).toBeNaN();
    expect(parseTarget("1:3x")).toBeNaN();
    expect(formatTarget(90)).toBe("01:30");
    expect(formatTarget(3725)).toBe("1:02:05");
  });

  it("validates each field in plain words", () => {
    const ok = draftOf("Cut");
    expect(validate(ok)).toEqual({});
    expect(validate({ ...ok, name: "  ", width: "0", height: "8000", target: "0" })).toEqual({
      name: "Enter a project name.",
      width: "Enter a positive whole number.",
      height: "Use 16 to 4096 pixels.",
      target: "Enter minutes and seconds, like 01:30.",
    });
    expect(validate({ ...ok, target: "24:00:01" }).target).toBe("Use 24 hours or less.");
  });

  it("patches only what changed, and a new project leaves out an empty target", () => {
    const from = draftOf("Cut");
    expect(patchOf(from, { ...from, name: " Cut " })).toEqual({});
    expect(patchOf({ ...from, target: "01:00" }, { ...from, name: "Next", width: "1080", rate: "25", target: "" })).toEqual({ title: "Next", width: 1080, rate: "25", target: null });
    expect(newSettings(from)).toEqual({ width: 1920, height: 1080, rate: "30", audioRate: 48000 });
    expect(newSettings({ ...from, target: "00:45" })).toMatchObject({ target: 45 });
  });
});
