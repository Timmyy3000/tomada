import { expect, it } from "vitest";
import { fileOf, MAIN, nameFor, nextTitle, titleOf, versionId, versionOf } from "../versions";

it("gives each version an id beside its file's, and finds both in it again", () => {
  for (const file of ["cuts/First cut.toma", "C:\\Films\\Größe 2?.toma", "/Users/ana/a.toma"]) {
    const id = versionId(file, "summer-cut");
    expect(id).not.toBe(file);
    expect([fileOf(id), versionOf(id)]).toEqual([file, "summer-cut"]);
    expect([versionId(id, MAIN), versionOf(file), fileOf(file)]).toEqual([file, MAIN, file]);
    // From one version to the next, never one inside the other.
    expect(versionId(id, "other")).toBe(versionId(file, "other"));
  }
});

it("makes names the engine takes out of whatever is typed, none of them twice", () => {
  expect(nameFor("Für Instagram, hochkant!", [])).toBe("fur-instagram-hochkant");
  expect(nameFor("短い版", [])).toBe("version");
  expect(nameFor("Main", [MAIN])).toBe("main-2");
  expect(nameFor("Short", ["short", "Short-2"])).toBe("short-3");
  expect(nameFor("x".repeat(200), []).length).toBeLessThanOrEqual(64);
  for (const title of ["a b", "--", "Größe", "1/2"]) expect(nameFor(title, [])).toMatch(/^[A-Za-z0-9_-]{1,64}$/);
});

it("calls a version by its title, else by its name as words", () => {
  expect([titleOf(MAIN), titleOf("summer-cut"), titleOf("a", "  Kurz "), titleOf("a_b", null)]).toEqual(["Main version", "Summer cut", "Kurz", "A b"]);
  const v = (title: string) => ({ name: title, title, tip: 0, origin: 0 });
  expect(nextTitle([v("Main version")])).toBe("Version 2");
  expect(nextTitle([v("version 2"), v("Version 3")])).toBe("Version 4");
});
