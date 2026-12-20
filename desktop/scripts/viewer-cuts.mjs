// Plays the demo timeline across its cuts in headless Chromium and checks that the viewer never
// presents a black or empty frame while a clip is under the playhead. Also reports play start
// (play pressed → first new frame) and the cut gap (time with no frame of either clip at a cut).
//
// Usage, from desktop/:
//   bun run fixtures:media && npx vite build
//   npx vite preview --port 4791 --strictPort &      # or any static server for dist/
//   URL=http://127.0.0.1:4791/ node scripts/viewer-cuts.mjs [runs]
// Set CHROMIUM_PATH to a Chromium/Chrome binary if Playwright's cache isn't present.
// Exit code 1 when any black frame is seen.
import { chromium } from "playwright-core";
import { existsSync, readdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const url = process.env.URL ?? "http://127.0.0.1:4791/";
const runs = Number(process.argv[2] ?? 3);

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

/**
 * Runs in the page. Every animation frame, finds the picture on screen and draws it into a tiny
 * canvas: no element on screen, an element with no decoded frame, or an all-black frame is "black".
 * Works on the pooled viewer (data-visible) and on a single-element viewer (the one not hidden).
 */
function installSampler() {
  const canvas = document.createElement("canvas");
  canvas.width = 32;
  canvas.height = 18;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  const visible = () =>
    document.querySelector("video[data-visible]") ??
    (document.querySelector("video[data-slot]") ? null : document.querySelector("video:not([hidden])"));
  const samples = [];
  window.__samples = samples;
  const tick = () => {
    const v = visible();
    let luma = -1;
    let src = v?.getAttribute("src") ?? null;
    if (v && src && v.readyState >= 2) {
      ctx.drawImage(v, 0, 0, 32, 18);
      const d = ctx.getImageData(0, 0, 32, 18).data;
      let sum = 0;
      for (let i = 0; i < d.length; i += 4) sum += 0.2126 * d[i] + 0.7152 * d[i + 1] + 0.0722 * d[i + 2];
      luma = sum / (d.length / 4);
    }
    samples.push({ t: performance.now(), src, luma, time: v ? v.currentTime : -1, playhead: document.querySelector('[aria-label="Playhead"]')?.getAttribute("aria-valuenow") });
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

const isBlack = (s) => s.luma < 6;

async function oneRun(browser, run) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto(url);
  await page.getByRole("button", { name: /First walkthrough/ }).first().click();
  const slider = page.getByRole("slider", { name: "Playhead" });
  await slider.waitFor();
  // Mute the preview: autoplay with sound is not the point here.
  await page.getByRole("button", { name: "Mute preview" }).click();
  // Park the playhead at 0:04 (Home, then four one-second steps), two seconds before the street → interview cut.
  await slider.focus();
  await page.keyboard.press("Home");
  for (let i = 0; i < 4; i++) await page.keyboard.press("PageUp");
  await page.waitForTimeout(1500);
  await page.evaluate(installSampler);
  await page.waitForTimeout(200);
  const pressedAt = await page.evaluate(() => {
    const b = [...document.querySelectorAll("button")].find((x) => x.getAttribute("aria-label") === "Play");
    const t = performance.now();
    b.click();
    return t;
  });
  // Plays 0:04 → ~0:10.5: the street → interview cut at 0:06 is inside.
  await page.waitForTimeout(6500);
  const result = await page.evaluate((pressedAt) => {
    const s = window.__samples;
    const measures = performance.getEntriesByType("measure").filter((m) => m.name.startsWith("viewer.")).map((m) => ({ name: m.name, ms: m.duration }));
    return { samples: s, measures, pressedAt };
  }, pressedAt);
  await page.close();

  const after = result.samples.filter((s) => s.t >= pressedAt);
  const before = result.samples.filter((s) => s.t < pressedAt);
  // Play start: press → first sample whose media time moved on from the paused frame.
  const paused = before.at(-1)?.time ?? 0;
  const moved = after.find((s) => s.time > paused + 1e-3 && !isBlack(s));
  const playStart = moved ? moved.t - pressedAt : NaN;
  // Black: any sample after the press (and the paused ones before it) with no frame drawn.
  const black = result.samples.filter(isBlack);
  // Cut gap: from the last street sample to the first interview sample with a frame.
  const lastStreet = after.findLastIndex((s) => s.src?.includes("street") && !isBlack(s));
  const firstInterview = after.findIndex((s, i) => i > lastStreet && s.src?.includes("interview") && !isBlack(s));
  const frameMs = 1000 / 60;
  const cutGap = lastStreet >= 0 && firstInterview > 0 ? Math.max(0, after[firstInterview].t - after[lastStreet].t - frameMs) : NaN;
  return { run, playStart, cutGap, black: black.length, blackAt: black.slice(0, 5).map((s) => ({ src: s.src, playhead: s.playhead, ready: s.luma })), samples: result.samples.length, measures: result.measures, errors };
}

const browser = await chromium.launch({ executablePath: findChromium(), args: ["--autoplay-policy=no-user-gesture-required"] });
const results = [];
for (let r = 1; r <= runs; r++) results.push(await oneRun(browser, r));
await browser.close();
for (const r of results) {
  console.log(
    `run ${r.run}: play start ${r.playStart.toFixed(0)} ms, cut gap ${r.cutGap.toFixed(0)} ms, black samples ${r.black}/${r.samples}` +
      (r.measures.length ? `, trace ${r.measures.map((m) => `${m.name}=${m.ms.toFixed(0)}ms`).join(" ")}` : ", no viewer.* trace") +
      (r.black ? `\n  first black: ${JSON.stringify(r.blackAt)}` : "") +
      (r.errors.length ? `\n  page errors: ${r.errors.join("; ")}` : ""),
  );
}
process.exit(results.some((r) => r.black > 0) ? 1 : 0);
