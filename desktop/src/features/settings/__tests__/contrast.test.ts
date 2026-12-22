import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { PALETTES } from "../palettes";

// Placeholders read at 4.5:1 or better on a search field (--color-hover) in every palette and appearance.
const SRC = `${process.cwd()}/src/styles/`; // Vitest runs from app/desktop.
const css = (name: string) => readFileSync(SRC + name, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

/** Custom properties of every innermost block whose selector is exactly `selector`, later ones winning. */
function vars(sheet: string, selector: string): Record<string, string> {
  const blocks = [...sheet.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter((m) => m[1]!.trim().replace(/\s+/g, " ") === selector);
  if (!blocks.length) throw new Error(`no block ${selector}`);
  return Object.fromEntries(blocks.flatMap((b) => [...b[2]!.matchAll(/(--[\w-]+):\s*([^;]+);/g)].map((m) => [m[1]!, m[2]!.trim()])));
}

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
}
function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi! + 0.05) / (lo! + 0.05);
}

describe("placeholder contrast", () => {
  const tokens = css("tokens.css");
  const palettes = css("palettes.css");
  const base = { light: vars(tokens, ':root, :root[data-theme="light"]'), dark: vars(tokens, ':root[data-theme="dark"]') };

  it("placeholders use the muted text token at full opacity", () => {
    expect(css("global.css")).toMatch(/::placeholder\s*\{[^}]*color:\s*var\(--color-text-muted\);[^}]*opacity:\s*1;/);
  });

  for (const { id: palette } of PALETTES) {
    for (const look of ["light", "dark"] as const) {
      it(`${palette} ${look} is at least 4.5:1`, () => {
        const block = (of: string) => vars(palettes, look === "light" ? `:root${of}` : `:root${of}[data-theme="dark"]`);
        // Every palette but Neutral stands on Slate's values.
        const own = { ...base[look], ...(palette === "default" ? {} : block("[data-palette]")), ...(palette === "default" || palette === "slate" ? {} : block(`[data-palette="${palette}"]`)) };
        const field = own["--color-hover"]!;
        const text = own["--color-text-muted"]!;
        expect(contrast(text, field)).toBeGreaterThanOrEqual(4.5);
      });
    }
  }
});
