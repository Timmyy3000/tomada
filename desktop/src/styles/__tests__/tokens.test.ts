import { readdirSync, readFileSync } from "node:fs";
import { expect, it } from "vitest";

const SRC = `${process.cwd()}/src/`;
const sheets = readdirSync(SRC, { recursive: true, encoding: "utf8" })
  .filter((f) => f.endsWith(".css"))
  .map((f) => [f.replaceAll("\\", "/"), readFileSync(SRC + f, "utf8").replace(/\/\*[\s\S]*?\*\//g, "")] as const);

it("colours come from tokens: no stylesheet outside styles/ has one of its own", () => {
  const raw = sheets.filter(([f]) => !f.startsWith("styles/")).flatMap(([f, css]) => css.split("\n").filter((l) => /#[0-9a-f]{3,8}\b|\b(rgb|hsl|oklch)a?\(/i.test(l)).map((l) => `${f}: ${l.trim()}`));
  expect(raw).toEqual([]);
});

it("every token used is defined, in light, in dark and where the system says dark", () => {
  const defined = new Set(sheets.flatMap(([, css]) => [...css.matchAll(/(--[\w-]+)\s*:/g)].map((m) => m[1])));
  const used = sheets.flatMap(([f, css]) => [...css.matchAll(/var\((--(?:color|clip|space|radius|type|weight|shadow|look|meter|tint|size)-[\w-]+)/g)].map((m) => [f, m[1]!] as const));
  // --clip-tint is set on each clip.
  expect(used.filter(([, t]) => !defined.has(t) && t !== "--clip-tint").map(([f, t]) => `${f}: ${t}`)).toEqual([]);

  const tokens = sheets.find(([f]) => f === "styles/tokens.css")![1];
  const names = (from: string) => {
    const at = tokens.indexOf(from);
    return [...tokens.slice(at, tokens.indexOf("}", at)).matchAll(/(--(?:color|clip|shadow)-[\w-]+):\s*([^;]+);/g)].map((m) => `${m[1]}: ${m[2]}`);
  };
  const dark = names(':root[data-theme="dark"]');
  expect(names(':root:not([data-theme="light"])')).toEqual(dark);
  const name = (d: string) => d.split(":")[0];
  expect(names(':root[data-theme="light"]').map(name)).toEqual(dark.map(name));
});
