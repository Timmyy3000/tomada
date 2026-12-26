// look.mjs <page folder> <out folder>: the page in a browser: every computer and choice, phone and wide. Says what is broken: pictures, sideways scrolling, links to nowhere.
import { createRequire } from "node:module"; import fs from "node:fs"; import http from "node:http"; import path from "node:path";
const { chromium } = createRequire(process.env.PW)("playwright-core"); const [dir, out] = process.argv.slice(2); fs.mkdirSync(out, { recursive: true });
const type = { ".html": "text/html", ".css": "text/css", ".js": "text/javascript", ".webp": "image/webp", ".svg": "image/svg+xml", ".ttf": "font/ttf" };
const srv = http.createServer((q, r) => { let f = path.join(dir, decodeURIComponent(new URL(q.url, "http://x").pathname)); if (fs.existsSync(f) && fs.statSync(f).isDirectory()) f = path.join(f, "index.html"); if (!fs.existsSync(f)) { r.writeHead(404); return r.end(); } r.writeHead(200, { "content-type": type[path.extname(f)] ?? "application/octet-stream" }); fs.createReadStream(f).pipe(r); }).listen(0); const at = `http://127.0.0.1:${srv.address().port}${process.env.AT ?? "/"}`;
const b = await chromium.launch({ executablePath: process.env.CHROME, args: ["--no-sandbox"] });
for (const [size, w, h, s] of [["wide", 1440, 900, 1], ["phone", 390, 844, 2]]) for (const os of ["win", "mac"]) for (const agent of ["claude", "codex"]) {
  const c = await b.newContext({ viewport: { width: w, height: h }, deviceScaleFactor: s }), p = await c.newPage(), bad = [];
  p.on("requestfailed", (r) => bad.push("failed " + r.url())); p.on("response", (r) => r.status() >= 400 && r.url().startsWith("http://127") && bad.push(`${r.status()} ${r.url()}`)); p.on("pageerror", (e) => bad.push(e.message));
  await p.addInitScript(([o, a]) => { localStorage.setItem("start-os", o); localStorage.setItem("start-agent", a); }, [os, agent]);
  await p.goto(at); await p.evaluate(() => { document.querySelectorAll("img").forEach((i) => (i.loading = "eager")); document.querySelectorAll("details").forEach((d) => (d.open = true)); }); await p.waitForLoadState("networkidle"); await p.waitForTimeout(400);
  const said = await p.evaluate(() => {
    const seen = (e) => e.offsetParent !== null, out = [];
    if (document.documentElement.scrollWidth > innerWidth) out.push(`sideways: ${document.documentElement.scrollWidth} > ${innerWidth}`);
    for (const i of document.querySelectorAll("img")) if (seen(i)) { if (!i.naturalWidth) out.push("no picture: " + i.src); else if (Math.abs(i.clientWidth * i.naturalHeight / i.naturalWidth - i.clientHeight) > 1.5) out.push(`squeezed: ${i.src}`); if (!i.alt) out.push("no words for " + i.src); }
    for (const a of document.querySelectorAll('a[href^="#"]')) if (!document.querySelector(a.getAttribute("href"))) out.push("goes nowhere: " + a.outerHTML);
    for (const e of document.querySelectorAll(".body h3, .body p, .body li, summary")) if (seen(e) && !e.innerText.trim()) out.push("empty: " + e.outerHTML.slice(0, 80));
    return out; });
  const f = `${size}-${os}-${agent}`; await p.screenshot({ path: path.join(out, f + ".png"), fullPage: true });
  for (const id of ["hand", "chat", "wrong"]) await p.locator("#" + id).screenshot({ path: path.join(out, `${f}-${id}.png`) });
  console.log(f, [...bad, ...said].join("; ") || "fine", await p.evaluate(() => document.documentElement.scrollHeight)); if (size === "wide") fs.writeFileSync(path.join(out, f + ".txt"), await p.locator("main").innerText()); await c.close();
}
await b.close(); srv.close(); process.exit(0);
