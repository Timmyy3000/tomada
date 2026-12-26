import { describe, expect, it } from "vitest";
import {
  PathError,
  baseName,
  isWindowsPath,
  joinNative,
  normalizeAbsolute,
  readableFolder,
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

describe("readableFolder", () => {
  const ANNA = "C:\\Users\\Anna", MAC = "/Users/anna";
  it.each([
    ["their own Documents", "C:\\Users\\Anna\\Documents\\Tomada\\exports", ANNA, "Documents > Tomada > exports"],
    ["written another way", "\\\\?\\c:\\users\\anna\\Documents\\Tomada\\exports", "C:\\Users\\Anna\\", "Documents > Tomada > exports"],
    ["Documents in OneDrive", "C:\\Users\\Anna\\OneDrive\\Documents\\Tomada\\exports", ANNA, "OneDrive > Documents > Tomada > exports"],
    ["another person's, whose name begins the same", "C:\\Users\\Anna2\\Films\\exports", ANNA, "C: > Users > Anna2 > Films > exports"],
    ["right in their own folder", "C:\\Users\\Anna\\exports", ANNA, "Anna > exports"],
    ["another drive", "D:\\Films\\Holiday\\exports", ANNA, "D: > Films > Holiday > exports"],
    ["the drive itself", "D:\\exports", ANNA, "D: > exports"],
    ["a network folder", "\\\\server\\films\\Holiday\\exports", ANNA, "\\\\server > films > Holiday > exports"],
    ["a network folder, as the engine writes it", "\\\\?\\UNC\\server\\films\\exports", ANNA, "\\\\server > films > exports"],
    ["their own folder on the network", "\\\\server\\home\\anna\\Documents\\exports", "\\\\server\\home\\anna", "Documents > exports"],
    ["their own folder not known", "C:\\Users\\Anna\\Documents\\exports", null, "C: > Users > Anna > Documents > exports"],
    ["a Mac's Documents", "/Users/anna/Documents/Tomada/exports", MAC, "Documents > Tomada > exports"],
    ["iCloud Drive", "/Users/anna/Library/Mobile Documents/com~apple~CloudDocs/Films/exports", MAC, "iCloud Drive > Films > exports"],
    ["another cloud on a Mac", "/Users/anna/Library/CloudStorage/OneDrive-Personal/Films/exports", MAC, "OneDrive-Personal > Films > exports"],
    ["another person's on a Mac", "/Users/anna2/Films/exports", MAC, "/Users > anna2 > Films > exports"],
    ["another disk of a Mac", "/Volumes/Big Disk/Films/exports", MAC, "Big Disk > Films > exports"],
    ["elsewhere on a Mac", "/opt/films/exports", MAC, "/opt > films > exports"],
  ])("%s", (_, path, home, shown) => {
    expect(readableFolder(path, home).join(" > ")).toBe(shown);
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
    expect(relativeToRoot("C:\\Users\\Me\\Tomada", "c:/users/me/tomada/media/a.mp4")).toBe("media/a.mp4");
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
