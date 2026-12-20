// Capture the running dev server at 1440×900 in light and dark.
// Usage: bun run dev (in another shell), then `node scripts/screenshots.mjs [outDir]`.
// Set CHROMIUM_PATH to a local Chromium/Chrome binary if Playwright's cache isn't present.
import { chromium } from "playwright-core";
import { existsSync, mkdirSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const out = process.argv[2] ?? "screenshots";
const url = process.env.URL ?? "http://127.0.0.1:5173/";
mkdirSync(out, { recursive: true });

function findChromium() {
  if (process.env.CHROMIUM_PATH) return process.env.CHROMIUM_PATH;
  const cache = join(homedir(), ".cache", "ms-playwright");
  if (!existsSync(cache)) return undefined;
  for (const dir of readdirSync(cache).filter((d) => d.startsWith("chromium-")).sort().reverse()) {
    const bin = join(cache, dir, "chrome-linux64", "chrome");
    if (existsSync(bin)) return bin;
  }
  return undefined;
}

const browser = await chromium.launch({ executablePath: findChromium(), args: ["--autoplay-policy=no-user-gesture-required"] });
for (const scheme of ["light", "dark"]) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, colorScheme: scheme });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  await page.goto(url);
  await page.waitForTimeout(800);
  await page.screenshot({ path: join(out, `home-${scheme}.png`) });
  const open = page.getByRole("button", { name: /First walkthrough/ }).first();
  if (await open.count()) {
    await open.click();
    await page.waitForTimeout(1200);
    await page.screenshot({ path: join(out, `editor-${scheme}.png`) });
  }
  if (errors.length) console.log(`${scheme} console errors:\n  ${errors.join("\n  ")}`);
  await page.close();
}
await browser.close();
console.log(`Saved to ${out}/`);
