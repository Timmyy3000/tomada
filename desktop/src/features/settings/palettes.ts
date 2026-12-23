/** Colour themes (24A). The tokens live in styles/palettes.css; these are the swatch colours, per appearance. */
export type Palette = "default" | "slate" | "ocean" | "forest" | "plum" | "ember";

export const PALETTES: { id: Palette; label: string }[] = [
  { id: "default", label: "Neutral" },
  { id: "slate", label: "Slate" },
  { id: "ocean", label: "Ocean" },
  { id: "forest", label: "Forest" },
  { id: "plum", label: "Plum" },
  { id: "ember", label: "Ember" },
];

/** [panel, hover, accent] for each palette and appearance; mirrors palettes.css (and tokens.css for Neutral, saved as "default"). */
export const SWATCHES: Record<Palette, Record<"light" | "dark", [string, string, string]>> = {
  default: { light: ["#f8f8f7", "#e0e0de", "#2c50cf"], dark: ["#171717", "#2c2c2c", "#a9c1ff"] },
  slate: { light: ["#f4f4f1", "#edeeeb", "#324de4"], dark: ["#1c1d21", "#2c2e34", "#a5baff"] },
  ocean: { light: ["#f6fbfd", "#e0edf3", "#005c82"], dark: ["#182631", "#274354", "#69c7f2"] },
  forest: { light: ["#f6fbf8", "#e1eee6", "#146042"], dark: ["#1b2925", "#30483f", "#8ddbb2"] },
  plum: { light: ["#fbf8fd", "#eee5f3", "#733c88"], dark: ["#2b2231", "#4a3651", "#d7a5f0"] },
  ember: { light: ["#fdf9f6", "#f4e7de", "#913f18"], dark: ["#302622", "#503a32", "#fbb78d"] },
};

/**
 * A tile's ground, and in dark the two greys the design draws its blocks and short line in (in light it takes the panel
 * and hover colours above).
 */
export const TILES: Record<Palette, { light: string; dark: string; block: string; line: string }> = {
  default: { light: "#e6e6e5", dark: "#0d0d0d", block: "#1b1b1b", line: "#2c2c2c" },
  slate: { light: "#fafaf8", dark: "#151619", block: "#1f2126", line: "#2f3239" },
  ocean: { light: "#eaf2f6", dark: "#111d26", block: "#1b2c38", line: "#2a4859" },
  forest: { light: "#ebf3ee", dark: "#131f1b", block: "#1e2f29", line: "#334d43" },
  plum: { light: "#f3eef6", dark: "#211927", block: "#302638", line: "#503a58" },
  ember: { light: "#f6efea", dark: "#251d19", block: "#362b26", line: "#573f36" },
};

export const isPalette = (v: unknown): v is Palette => PALETTES.some((p) => p.id === v);
