import { readdirSync, readFileSync } from "node:fs";
import { afterEach, describe, expect, it } from "vitest";
import { installInputModality, isNavigationKey } from "../inputModality";

// Every stylesheet under src, as text (Vitest doesn't load CSS contents through imports).
const SRC = `${process.cwd()}/src/`; // Vitest runs from app/desktop.
const sheets = readdirSync(SRC, { recursive: true, encoding: "utf8" })
  .filter((f) => f.endsWith(".css"))
  .map((file) => [file, readFileSync(SRC + file, "utf8")] as const);

/** Innermost `selector { declarations }` blocks, so rules inside @media are found too. */
function rules(css: string): { selector: string; body: string }[] {
  const clean = css.replace(/\/\*[\s\S]*?\*\//g, "");
  return [...clean.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ selector: m[1]!.trim(), body: m[2]! }));
}

/** Declarations that draw something: an outline that isn't `none`/0, any box-shadow but `none`, or a border change. */
function drawsRing(body: string): boolean {
  return body.split(";").some((decl) => {
    const [prop, ...rest] = decl.split(":");
    const name = prop?.trim() ?? "";
    const value = rest.join(":").trim();
    if (!value) return false;
    if (name === "outline" || name === "outline-style" || name === "outline-width") return !/^(none|0(px)?)$/.test(value);
    if (name === "box-shadow") return value !== "none";
    return name.startsWith("border");
  });
}

const all = sheets.flatMap(([file, css]) => rules(css).map((r) => ({ ...r, file })));

describe("focus styles (decision 0040)", () => {
  it("finds the stylesheets", () => {
    expect(all.some((r) => r.file.endsWith("global.css"))).toBe(true);
  });

  it("no plain :focus rule draws an outline, box-shadow or border", () => {
    const bad = all.filter((r) => /:focus(?![-\w])/.test(r.selector) && drawsRing(r.body));
    expect(bad.map((r) => `${r.file}: ${r.selector}`)).toEqual([]);
  });

  it("every visible focus effect is gated on keyboard modality", () => {
    const bad = all.filter((r) => /:focus-(visible|within)/.test(r.selector) && r.selector.split(",").some((s) => /:focus-(visible|within)/.test(s) && !s.includes('data-input="keyboard"')) && drawsRing(r.body));
    expect(bad.map((r) => `${r.file}: ${r.selector}`)).toEqual([]);
  });

  it("only global.css draws the ring; components tune it with custom properties", () => {
    const bad = all.filter((r) => !r.file.endsWith("global.css") && /:focus/.test(r.selector) && drawsRing(r.body));
    expect(bad.map((r) => `${r.file}: ${r.selector}`)).toEqual([]);
  });

  it("text fields are excluded from the ring", () => {
    const ring = all.find((r) => r.file.endsWith("global.css") && r.selector.includes('data-input="keyboard"') && r.body.includes("outline:"));
    expect(ring?.selector).toMatch(/:not\(input:not\(\[type="range"\]/);
    expect(ring?.selector).toContain("textarea");
    expect(ring?.selector).toContain("[contenteditable]");
  });
});

describe("input modality", () => {
  let stop: (() => void) | null = null;
  afterEach(() => {
    stop?.();
    stop = null;
  });
  const html = () => document.documentElement;
  const key = (init: KeyboardEventInit) => window.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, ...init }));

  it("starts as pointer", () => {
    stop = installInputModality();
    expect(html().dataset.input).toBe("pointer");
  });

  it("switches to keyboard on Tab and arrows, back to pointer on any press", () => {
    stop = installInputModality();
    key({ key: "Tab" });
    expect(html().dataset.input).toBe("keyboard");
    window.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    expect(html().dataset.input).toBe("pointer");
    key({ key: "ArrowDown" });
    expect(html().dataset.input).toBe("keyboard");
    window.dispatchEvent(new Event("pointerdown", { bubbles: true }));
    expect(html().dataset.input).toBe("pointer");
  });

  it("shortcuts and typing leave the modality alone", () => {
    stop = installInputModality();
    for (const init of [{ key: " " }, { key: "Escape" }, { key: "Enter" }, { key: "a" }, { key: "z", ctrlKey: true }, { key: "ArrowLeft", altKey: true }]) key(init);
    expect(html().dataset.input).toBe("pointer");
    key({ key: "Tab", shiftKey: true });
    expect(html().dataset.input).toBe("keyboard");
    key({ key: "Escape" });
    expect(html().dataset.input).toBe("keyboard");
  });

  it("stops tracking and clears the attribute", () => {
    stop = installInputModality();
    stop();
    stop = null;
    expect(html().dataset.input).toBeUndefined();
    key({ key: "Tab" });
    expect(html().dataset.input).toBeUndefined();
  });

  it("classifies navigation keys", () => {
    expect(isNavigationKey({ key: "Home", ctrlKey: false, metaKey: false, altKey: false })).toBe(true);
    expect(isNavigationKey({ key: "Tab", ctrlKey: true, metaKey: false, altKey: false })).toBe(false);
    expect(isNavigationKey({ key: "s", ctrlKey: false, metaKey: false, altKey: false })).toBe(false);
  });
});
