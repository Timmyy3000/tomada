import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const css = readFileSync(`${process.cwd()}/src/styles/global.css`, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
const rule = (selector: RegExp) => css.match(new RegExp(`${selector.source}\\s*\\{([^}]*)\\}`))?.[1] ?? "";

describe("text selection (native feel)", () => {
  it("the app chrome isn't selectable", () => {
    expect(rule(/\nbody/)).toMatch(/user-select:\s*none/);
  });

  it("fields and marked content stay selectable, controls inside them don't", () => {
    const text = rule(/input,\s*textarea,\s*\[contenteditable\]:not\(\[contenteditable="false"\]\),\s*\.selectable/);
    expect(text).toMatch(/user-select:\s*text/);
    expect(rule(/\.selectable :is\(button, \[role="button"\], \[role="menu"\]\)/)).toMatch(/user-select:\s*none/);
  });
});
