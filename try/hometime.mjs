// hometime.mjs: how long the start page's list takes in the installed app, asked for 30 times, and when the page first showed it; three starts.
import { createRequire } from "node:module"; import { execSync, spawn } from "node:child_process";
const { chromium } = createRequire("C:/in/x.js")("playwright-core"), APP = `${process.env.LOCALAPPDATA}\\Tomada`, sleep = (ms) => new Promise((r) => setTimeout(r, ms));
for (let start = 1; start <= 4; start++) {
  spawn(`${APP}\\tomada-desktop.exe`, [], { detached: true, stdio: "ignore" }).unref(); let b, p;
  for (let i = 0; i < 300 && !b; i++) b = await chromium.connectOverCDP("http://127.0.0.1:9448").catch(() => sleep(50));
  for (let i = 0; i < 200 && !(p = b.contexts()[0].pages().find((x) => /tauri/.test(x.url()) && !/preview\.html/.test(x.url()))); i++) await sleep(20);
  await p.getByRole("list", { name: "Recent projects" }).waitFor({ timeout: 60000 }); await sleep(start === 1 ? 9000 : 4000);
  console.log(`PAGE start ${start}`, JSON.stringify(await p.evaluate(async () => {
    const shown = await new Promise((ok) => { new PerformanceObserver((l) => ok(l.getEntries().map((e) => [Math.round(e.startTime), e.element?.tagName, e.size]))).observe({ type: "largest-contentful-paint", buffered: true }); setTimeout(() => ok("none"), 1500); });
    const root = document.getElementById("root"), seen = [root[Object.keys(root).find((k) => k.startsWith("__reactContainer"))]]; let store; for (let f; !store && (f = seen.pop()); ) { if (f.memoizedProps?.value?.getState?.().exportVideo) store = f.memoizedProps.value; if (f.sibling) seen.push(f.sibling); if (f.child) seen.push(f.child); }
    const { client, recents } = store.getState(), mid = async (f, n = 30) => { const t = []; for (let i = 0; i < n; i++) { const a = performance.now(); await f(); t.push(performance.now() - a); } t.sort((a, b) => a - b); return [t[0], t[n >> 1], t[n - 1]].map((x) => +x.toFixed(1)); };
    const ask = (c, a) => window.__TAURI_INTERNALS__.invoke(c, a), cache = await caches.open("project-pictures"), key = (r) => `${location.origin}/project-pictures/${encodeURIComponent(r.path.replace(/\\/g, "/").toLowerCase())}`;
    return { shown, projects: recents.length, list: await mid(() => client.listRecents()), files: await mid(() => ask("project_files", { paths: recents.map((r) => r.path) })).catch(() => "not there"), recent: await mid(() => ask("recent_projects")), about: await mid(() => Promise.all(recents.map(async (r) => { const k = await cache.match(`${key(r)}/about`); return k && JSON.parse(await (await k.blob()).text()); }))), pictures: await mid(() => Promise.all(recents.map(async (r) => (await cache.match(key(r)))?.blob()))) };
  })));
  execSync("taskkill /IM tomada-desktop.exe /F"); await sleep(3000);
}
