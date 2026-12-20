// Demo-mode import timing in a real browser, through the app's own Import.
// Usage: bun run dev (in another shell), then
//   node scripts/import-bench-demo.mjs /path/to/media [/path/to/report.txt]
// Imports every clip in the folder on its own (not batch-*), then all batch-* files
// at once, and prints the app's performance report (the same one as
// Settings > Copy performance report). Set CHROMIUM_PATH if Playwright's cache isn't present.
import { chromium } from "playwright-core";
import { existsSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const dir = process.argv[2];
if (!dir) throw new Error("Give the media folder.");
const outFile = process.argv[3];
const url = process.env.URL ?? "http://127.0.0.1:5173/";

function findChromium() {
  if (process.env.CHROMIUM_PATH) return process.env.CHROMIUM_PATH;
  const cache = join(homedir(), ".cache", "ms-playwright");
  if (!existsSync(cache)) return undefined;
  for (const d of readdirSync(cache).filter((d) => d.startsWith("chromium-")).sort().reverse()) {
    const bin = join(cache, d, "chrome-linux64", "chrome");
    if (existsSync(bin)) return bin;
  }
  return undefined;
}

const files = readdirSync(dir).filter((n) => /\.(mp4|mov|mkv|webm|m4a|wav)$/i.test(n)).sort();
const singles = files.filter((n) => !n.startsWith("batch-"));
const batch = files.filter((n) => n.startsWith("batch-"));

const browser = await chromium.launch({ executablePath: findChromium() });
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
await page.goto(url);
await page.getByText("First walkthrough").first().click();
await page.getByRole("heading", { name: "First walkthrough" }).waitFor();
await page.evaluate(() => window.__tomadaPerf.clear());

const input = page.getByTestId("media-import-input");
async function importAll(names) {
  const t = Date.now();
  await input.setInputFiles(names.map((n) => join(dir, n)));
  // Tiles go when their file is ready; failed ones stay.
  await page.waitForFunction(() => document.querySelectorAll('[data-import-key]:not([data-stage="failed"])').length === 0, null, { timeout: 600_000 });
  const failed = await page.$$eval('[data-import-key][data-stage="failed"]', (els) => els.map((e) => e.textContent));
  return { ms: Date.now() - t, failed };
}

const lines = [];
for (const n of singles) {
  const r = await importAll([n]);
  lines.push(`${n}: ${r.ms} ms wall${r.failed.length ? `, FAILED: ${r.failed.join("; ")}` : ""}`);
}
if (batch.length) {
  const r = await importAll(batch);
  lines.push(`batch of ${batch.length}: ${r.ms} ms wall${r.failed.length ? `, ${r.failed.length} failed` : ""}`);
}
const report = await page.evaluate(() => window.__tomadaPerf.report({ recent: 200 }));
const text = `${lines.join("\n")}\n\n${report}`;
console.log(text);
if (outFile) writeFileSync(outFile, text);
await browser.close();
