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

/** A token's colour as #rrggbb, through var() and a color-mix of two colours in sRGB. */
function colour(own: Record<string, string>, value: string): string {
  const named = /^var\((--[\w-]+)\)$/.exec(value);
  if (named) return colour(own, own[named[1]!]!);
  const mix = /^color-mix\(in srgb, (.+?) (\d+)%, (.+)\)$/.exec(value);
  if (!mix) return value;
  const [a, b] = [colour(own, mix[1]!), colour(own, mix[3]!)];
  const part = Number(mix[2]) / 100;
  const at = (hex: string, i: number) => parseInt(hex.slice(i, i + 2), 16);
  return `#${[1, 3, 5].map((i) => Math.round(at(a, i) * part + at(b, i) * (1 - part)).toString(16).padStart(2, "0")).join("")}`;
}

describe("text contrast", () => {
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
        const own = { ...base[look], ...(palette === "default" ? {} : { ...vars(palettes, ":root[data-palette]"), ...block("[data-palette]") }), ...(palette === "default" || palette === "slate" ? {} : block(`[data-palette="${palette}"]`)) };
        // Text and what it stands on: fields and their units, controls in a menu, keys and headings of menus, a danger button, an agent's state.
        const pairs = [
          ["text-muted", "hover"],
          ["text-muted", "field"],
          ["text-muted", "control"],
          ["text-muted", "popover"],
          ["text-dim", "popover"],
          ["text-dim", "field"],
          ["text-muted", "menu"],
          ["text-dim", "menu"],
          ["text-muted", "menu-control"],
          ["error", "menu"],
          ["text-dim", "panel"],
          ["error", "error-bg"],
          ["error-strong", "error-bg-hover"],
          ["error-strong", "error-bg-pressed"],
          ["ok", "dialog"],
          ["warning", "dialog"],
        ];
        for (const [text, on] of pairs) expect(contrast(colour(own, `var(--color-${text})`), colour(own, `var(--color-${on})`)), `${text} on ${on}`).toBeGreaterThanOrEqual(4.5);
      });
    }
  }
});
