// Timeline visual conformance against design 10D.
//
//   bun run dev            (another shell)
//   node scripts/timeline-conformance.mjs [outDir]
//
// Captures conformance.html at 1096×363 (@1x and @2x, dark and light) into outDir.
// With REDLINE_DIR pointing at the redline folder (native/populated@1x.png), it
// also diffs the dark @1x capture against the redline per region and writes
// compare.html (side by side, overlay, diff). The redline stays outside the repo.
//
// Visual regression: with BASELINE_DIR set, each capture is compared to the
// same-named PNG there and the script exits 1 when any differs by more than
// MAX_DIFF (default 0.0002 = 0.02% of pixels; a 1 px font change is about 0.1%).
import { chromium } from "playwright-core";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const out = process.argv[2] ?? "conformance-out";
const url = process.env.URL ?? "http://127.0.0.1:5173/conformance.html";
const redline = process.env.REDLINE_DIR;
const baseline = process.env.BASELINE_DIR;
const maxDiff = Number(process.env.MAX_DIFF ?? 0.0002);
mkdirSync(out, { recursive: true });

const W = 1096;
const H = 363;
const exe = process.env.CHROMIUM_PATH ?? ["C:/Program Files/Google/Chrome/Application/chrome.exe", "/usr/bin/chromium", "/usr/bin/google-chrome"].find(existsSync);
const browser = await chromium.launch({ executablePath: exe });

async function capture(theme, scale) {
  const page = await browser.newPage({ viewport: { width: W, height: H }, deviceScaleFactor: scale, colorScheme: theme });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.goto(`${url}?theme=${theme}&w=${W}&h=${H}`);
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(300);
  const file = join(out, `populated-${theme}@${scale}x.png`);
  await page.screenshot({ path: file });
  if (errors.length) console.log(`${theme}@${scale}x page errors:\n  ${errors.join("\n  ")}`);
  await page.close();
  return file;
}

const shots = [];
for (const theme of ["dark", "light"]) for (const scale of [1, 2]) shots.push(await capture(theme, scale));

/** Decode PNGs and diff them in the browser (no image dependency). */
async function diff(aPath, bPath, regions, diffOut) {
  const page = await browser.newPage();
  const a = `data:image/png;base64,${readFileSync(aPath).toString("base64")}`;
  const b = `data:image/png;base64,${readFileSync(bPath).toString("base64")}`;
  const res = await page.evaluate(
    async ({ a, b, regions, tol }) => {
      const load = (src) => new Promise((r) => { const i = new Image(); i.onload = () => r(i); i.src = src; });
      const [ia, ib] = await Promise.all([load(a), load(b)]);
      const px = (img) => { const c = new OffscreenCanvas(img.width, img.height); const g = c.getContext("2d"); g.drawImage(img, 0, 0); return g.getImageData(0, 0, img.width, img.height); };
      const da = px(ia), db = px(ib);
      const w = Math.min(da.width, db.width), h = Math.min(da.height, db.height);
      const c = new OffscreenCanvas(w, h); const g = c.getContext("2d"); const d = g.createImageData(w, h);
      const out = [];
      for (const r of regions) {
        let bad = 0, n = 0;
        for (let y = r.y; y < r.y + r.h && y < h; y++) for (let x = r.x; x < r.x + r.w && x < w; x++) {
          if ((r.mask ?? []).some((m) => x >= m.x && x < m.x + m.w && y >= m.y && y < m.y + m.h)) continue;
          const by = y + (r.dy ?? 0);
          if (by < 0 || by >= db.height) continue;
          const ia_ = (y * da.width + x) * 4, ib_ = (by * db.width + x) * 4, o = (y * w + x) * 4;
          const delta = Math.max(Math.abs(da.data[ia_] - db.data[ib_]), Math.abs(da.data[ia_ + 1] - db.data[ib_ + 1]), Math.abs(da.data[ia_ + 2] - db.data[ib_ + 2]));
          n++;
          if (delta > tol) { bad++; d.data[o] = 255; d.data[o + 1] = 40; d.data[o + 2] = 90; d.data[o + 3] = 255; }
          else { d.data[o] = d.data[o + 1] = d.data[o + 2] = da.data[ia_] / 3; d.data[o + 3] = 255; }
        }
        out.push({ name: r.name, ratio: n ? bad / n : 0 });
      }
      g.putImageData(d, 0, 0);
      const blob = await c.convertToBlob();
      const buf = new Uint8Array(await blob.arrayBuffer());
      let bin = ""; for (const x of buf) bin += String.fromCharCode(x);
      return { regions: out, png: btoa(bin) };
    },
    { a, b, regions, tol: 24 },
  );
  await page.close();
  if (diffOut) writeFileSync(diffOut, Buffer.from(res.png, "base64"));
  return res.regions;
}

let failed = false;

if (redline) {
  const ref = join(redline, "native", "populated@1x.png");
  const mine = join(out, "populated-dark@1x.png");
  // 10D has a captions row between V2 and V1; the app has no captions model yet, so from V1 down
  // the app's rows are compared 32 px (26 + the 6 px gap) lower in the redline.
  const H_COL = 144;
  const regions = [
    { name: "toolbar", x: 0, y: 0, w: W, h: 37 },
    { name: "ruler", x: 0, y: 37, w: W, h: 26 },
    { name: "headers V3–V2", x: 0, y: 63, w: H_COL, h: 80 },
    {
      name: "lanes V3–V2 (thumb masked)",
      x: H_COL, y: 63, w: W - H_COL, h: 80,
      // Thumbnails: the app fixture uses flat grey frames, the redline real footage.
      mask: [{ x: 493, y: 99, w: 50, h: 44 }],
    },
    { name: "header V1 (link line)", x: 0, y: 149, w: H_COL, h: 50, dy: 32 },
    { name: "lanes V1 (thumbs masked)", x: H_COL, y: 149, w: W - H_COL, h: 44, dy: 32, mask: [{ x: 144, y: 149, w: 50, h: 44 }, { x: 376, y: 149, w: 50, h: 44 }, { x: 900, y: 149, w: 50, h: 44 }] },
    { name: "headers A1–A3", x: 0, y: 199, w: H_COL, h: 120, dy: 32 },
    { name: "lanes A1–A3", x: H_COL, y: 199, w: W - H_COL, h: 120, dy: 32 },
  ];
  const result = await diff(mine, ref, regions, join(out, "diff-10d.png"));
  console.log("Against redline 10D (share of pixels off by more than 24/255):");
  for (const r of result) console.log(`  ${r.name.padEnd(30)} ${(r.ratio * 100).toFixed(2)}%`);
  const img = (p) => `data:image/png;base64,${readFileSync(p).toString("base64")}`;
  writeFileSync(
    join(out, "compare.html"),
    `<!doctype html><meta charset=utf-8><title>Timeline vs 10D</title>
<style>body{background:#111;color:#ddd;font:13px system-ui;margin:16px}img{display:block;image-rendering:pixelated}.o{position:relative;width:${W}px;height:${H}px}.o img{position:absolute;inset:0}.o img+img{opacity:.5}table{border-collapse:collapse}td{padding:2px 12px}</style>
<h3>Redline 10D</h3><img src="${img(ref)}"><h3>App</h3><img src="${img(mine)}">
<h3>Overlay (app at 50%) <input type=range min=0 max=100 value=50 oninput="document.getElementById('ov').style.opacity=this.value/100"></h3><div class=o><img src="${img(ref)}"><img id=ov src="${img(mine)}"></div>
<h3>Diff (red: off by more than 24/255; rows from V1 down compared 32 px lower: no captions row yet)</h3><img src="${img(join(out, "diff-10d.png"))}">
<table>${result.map((r) => `<tr><td>${r.name}</td><td>${(r.ratio * 100).toFixed(2)}%</td></tr>`).join("")}</table>`,
  );
  console.log(`Comparison page: ${join(out, "compare.html")}`);
}

if (baseline) {
  for (const shot of shots) {
    const name = shot.split(/[\\/]/).pop();
    const base = join(baseline, name);
    if (!existsSync(base)) { console.log(`no baseline for ${name}`); failed = true; continue; }
    const [r] = await diff(shot, base, [{ name, x: 0, y: 0, w: 4000, h: 4000 }], join(out, `regress-${name}`));
    const ok = r.ratio <= maxDiff;
    if (!ok) failed = true;
    console.log(`${ok ? "ok  " : "FAIL"} ${name} ${(r.ratio * 100).toFixed(3)}%`);
  }
}

await browser.close();
console.log(`Saved to ${out}/`);
process.exit(failed ? 1 : 0);
