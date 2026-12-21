import { describe, expect, it } from "vitest";
import {
  PathError,
  baseName,
  isWindowsPath,
  joinNative,
  normalizeAbsolute,
  relativeToRoot,
  safeFileName,
  splitExt,
  stripVerbatimPrefix,
  toEngineRelative,
  uniqueName,
} from "../paths";

describe("normalizeAbsolute", () => {
  it.each([
    ["C:\\Users\\me\\a.mp4", "C:/Users/me/a.mp4"],
    ["c:/Users/me/./x/../a.mp4", "C:/Users/me/a.mp4"],
    ["\\\\?\\C:\\Users\\me\\a.mp4", "C:/Users/me/a.mp4"],
    ["\\\\server\\share\\dir\\a.mp4", "//server/share/dir/a.mp4"],
    ["\\\\?\\UNC\\server\\share\\a.mp4", "//server/share/a.mp4"],
    ["/home/me//x/a.mp4", "/home/me/x/a.mp4"],
    ["C:\\", "C:/"],
  ])("%s -> %s", (input, out) => {
    expect(normalizeAbsolute(input)).toBe(out);
  });

  it("refuses relative, climbing and incomplete paths", () => {
    expect(() => normalizeAbsolute("media/a.mp4")).toThrow(PathError);
    expect(() => normalizeAbsolute("C:\\..\\a")).toThrow(PathError);
    expect(() => normalizeAbsolute("\\\\server")).toThrow(PathError);
    expect(() => normalizeAbsolute("/a\0b")).toThrow(PathError);
  });
});

describe("stripVerbatimPrefix", () => {
  it("removes \\\\?\\ and maps \\\\?\\UNC\\ to \\\\", () => {
    expect(stripVerbatimPrefix("\\\\?\\C:\\W\\a.mp4")).toBe("C:\\W\\a.mp4");
    expect(stripVerbatimPrefix("\\\\?\\UNC\\srv\\share\\a.mp4")).toBe("\\\\srv\\share\\a.mp4");
    expect(stripVerbatimPrefix("C:\\W\\a.mp4")).toBe("C:\\W\\a.mp4");
    expect(stripVerbatimPrefix("/home/a.mp4")).toBe("/home/a.mp4");
  });
});

describe("relativeToRoot", () => {
  it("finds files inside a Windows root, ignoring case and separators", () => {
    expect(relativeToRoot("C:\\Users\\Me\\Tomada Test", "c:/users/me/tomada test/media/a.mp4")).toBe("media/a.mp4");
    expect(relativeToRoot("\\\\?\\C:\\W", "C:\\W\\x\\..\\a.mp4")).toBe("a.mp4");
    expect(relativeToRoot("\\\\srv\\share\\w", "\\\\?\\UNC\\srv\\share\\w\\a.mp4")).toBe("a.mp4");
  });

  it("returns null outside the root, for the root itself and for sibling prefixes", () => {
    expect(relativeToRoot("C:\\W", "D:\\W\\a.mp4")).toBeNull();
    expect(relativeToRoot("C:\\W", "C:\\W")).toBeNull();
    expect(relativeToRoot("C:\\W", "C:\\Wx\\a.mp4")).toBeNull();
    expect(relativeToRoot("C:\\W", "C:\\W\\..\\a.mp4")).toBeNull();
  });

  it("is case-sensitive on POSIX", () => {
    expect(relativeToRoot("/home/me/w", "/home/me/w/a.mp4")).toBe("a.mp4");
    expect(relativeToRoot("/home/me/w", "/home/me/W/a.mp4")).toBeNull();
  });
});

describe("toEngineRelative", () => {
  it("normalises to forward slashes", () => {
    expect(toEngineRelative("media\\a.mp4")).toBe("media/a.mp4");
    expect(toEngineRelative("./media//x/../a.mp4")).toBe("media/a.mp4");
  });

  it("refuses absolute paths and escapes", () => {
    for (const bad of ["/etc/passwd", "C:\\a", "c:a", "..\\a", "media/../../a", "", "."]) {
      expect(() => toEngineRelative(bad), bad).toThrow(PathError);
    }
  });
});

describe("small helpers", () => {
  it("joins with the root's separator", () => {
    expect(joinNative("C:\\W\\", "media", "a.mp4")).toBe("C:\\W\\media\\a.mp4");
    expect(joinNative("/home/w", "media/a.mp4")).toBe("/home/w/media/a.mp4");
    expect(joinNative("C:/W", "media")).toBe("C:/W/media");
  });

  it("splits names and bases", () => {
    expect(baseName("C:\\a\\b\\clip.mp4")).toBe("clip.mp4");
    expect(baseName("/a/b/")).toBe("b");
    expect(splitExt("clip.final.mp4")).toEqual(["clip.final", ".mp4"]);
    expect(splitExt(".hidden")).toEqual([".hidden", ""]);
  });

  it("makes names safe on Windows", () => {
    expect(safeFileName('a:b?"c.mp4')).toBe("a_b__c.mp4");
    expect(safeFileName("CON.mp4")).toBe("_CON.mp4");
    // A device name followed by any extension is still the device on Windows.
    expect(safeFileName("CON.final.mp4")).toBe("_CON.final.mp4");
    expect(safeFileName("aux.cut")).toBe("_aux.cut");
    expect(safeFileName("console.mp4")).toBe("console.mp4");
    expect(safeFileName("name. ")).toBe("name");
    expect(safeFileName("")).toBe("file");
  });

  it("detects Windows paths", () => {
    expect(isWindowsPath("C:\\a")).toBe(true);
    expect(isWindowsPath("\\\\srv\\s")).toBe(true);
    expect(isWindowsPath("/home")).toBe(false);
  });

  it("picks the first free name", async () => {
    const taken = new Set(["a.mp4", "a-1.mp4"]);
    expect(await uniqueName("a.mp4", async (n) => taken.has(n))).toBe("a-2.mp4");
    await expect(uniqueName("a.mp4", async () => true, 3)).rejects.toThrow(PathError);
  });
});
