// sand.mjs <label> <steps…>: drives the installed Tomada inside Windows Sandbox. Pictures and words go to C:\out.
import { createRequire } from "node:module";
import fs from "node:fs";
import { spawn, execSync } from "node:child_process";
const { chromium } = createRequire("C:/in/x.js")("playwright-core");
const [label, ...steps] = process.argv.slice(2);
const A = process.env.LOCALAPPDATA + "\\Tomada";
const log = (...a) => fs.appendFileSync(`C:/out/${label}.txt`, a.join(" ") + "\r\n");
let b, p, c;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const start = (file) => spawn(A + "\\tomada-desktop.exe", file ? [file] : [], { detached: true, stdio: "ignore", env: { ...process.env, PATH: "C:\\in\\claude;C:\\in\\codex\\bin;" + process.env.PATH, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9448 --mute-audio --autoplay-policy=no-user-gesture-required" } }).unref();
const attach = async (s = 60) => {
  b = null;
  for (let i = 0; i < s * 2 && !b; i++) b = await chromium.connectOverCDP("http://127.0.0.1:9448").catch(() => sleep(500));
  for (let i = 0; i < 60 && !(p = b?.contexts()[0].pages().find((x) => /tauri/.test(x.url()))); i++) await sleep(300);
  c = await p.context().newCDPSession(p);
  p.setDefaultTimeout(15000);
  await p.evaluate(() => { if (!window.__pol) { window.__pol = []; document.addEventListener("securitypolicyviolation", (e) => window.__pol.push(`${e.effectiveDirective} ${e.blockedURI}`)); } }); p.on("console", (m) => /Content Security Policy/i.test(m.text()) && log("POLICY", m.text().slice(0, 250)));
  p.on("pageerror", (e) => log("PAGE ERROR", e.message.slice(0, 200)));
};
const shot = async (n) => fs.writeFileSync(`C:/out/${label}-${n}.png`, Buffer.from((await c.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
const text = async (l) => (await (l ?? p.locator("body")).innerText()).replace(/\s*\n+\s*/g, " | ");
const wait = (ms) => p.waitForTimeout(ms);
const blur = () => p.evaluate(() => document.activeElement?.blur());
const at = () => p.locator('[role=slider][aria-label="Playhead"]').getAttribute("aria-valuetext");
const editor = () => p.locator("[data-clip-id]").first().waitFor({ timeout: 40000 });
const ps = (s) => execSync(`powershell -NoProfile -ExecutionPolicy Bypass -Command "${s}; exit 0"`, { encoding: "utf8" }).trim();
/** Types into Windows' own file window, once it is there. */
const typeInDialog = (keys) => {
  fs.writeFileSync("C:/out/dlg.ps1", `Add-Type -AssemblyName System.Windows.Forms; Start-Sleep -Milliseconds 2500; [System.Windows.Forms.SendKeys]::SendWait('${keys}'); Start-Sleep -Milliseconds 600; [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')`);
  spawn("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "C:\\out\\dlg.ps1"], { stdio: "ignore" });
};
const home = async () => {
  await p.keyboard.press("Escape");
  // What to do first, on a computer that has never had Tomada.
  const skip = p.getByRole("button", { name: "Skip", exact: true }); if (await skip.count()) { await shot("first"); await skip.click(); await wait(500); }
  const h = p.getByLabel("Back to projects");
  if (await h.count()) {
    await h.first().click();
    await wait(1500);
  }
};
const stored = () => p.evaluate(() => JSON.stringify(Object.fromEntries(Object.entries(localStorage).filter(([k]) => /theme|palette|layout|provider/.test(k)))));
const S = {
  start: async () => { start(); await attach(); await wait(4000); await shot("home"); return (await text()).slice(0, 600); },
  attach: async () => attach(10),
  look: async () => { await shot("look"); return (await text()).slice(0, 900); },
  home: async () => { await home(); await shot("home2"); return (await text()).slice(0, 500); },
  open: async () => { await p.getByText("In workspace", { exact: true }).first().click(); await editor(); await wait(4000); await shot("open"); },
  openelse: async () => { await p.getByText("Elsewhere", { exact: true }).first().click(); await editor(); await wait(4000); await shot("openelse"); },
  play: async () => { await blur(); await p.keyboard.press("Home"); const a = await at(); await p.keyboard.press("Space"); await wait(2500); await shot("playing"); const z = await at(); await p.keyboard.press("Space"); return `${a} -> ${z}`; },
  trace: async () => {
    await p.getByRole("button", { name: "Mute A1" }).first().click();
    await wait(1500);
    await p.keyboard.press("Control+,");
    await wait(700);
    await p.locator("label").filter({ hasText: "Forest" }).first().click();
    await wait(400);
    await shot("trace");
    await p.keyboard.press("Escape");
    return stored();
  },
  stored,
  second: async () => { start("C:\\Films\\Elsewhere.toma"); await wait(6000); await editor(); await shot("second"); return (await text()).slice(0, 200); },
  doubleclick: async () => { ps("Start-Process 'C:\\Films\\Elsewhere.toma'"); await wait(7000); await editor(); await shot("doubleclick"); return (await text()).slice(0, 160); },
  muted: async () => p.getByRole("button", { name: /^(Mute|Unmute) A1$/ }).first().getAttribute("aria-label"),
  export: async () => {
    await p.getByRole("button", { name: "Export", exact: true }).first().click();
    await wait(1500);
    await p.getByRole("dialog").getByRole("button", { name: /^Export/ }).last().click();
    const t = Date.now();
    while (Date.now() - t < 300000 && !(await p.getByRole("button", { name: "Show in folder" }).count()) && !/be exported|failed/i.test(await text())) await wait(500);
    await shot("exported");
    const r = `${Date.now() - t} ms; ${(await text()).match(/[^|]*(xported|ailed|xport)[^|]*/g)?.slice(0, 5).join(";")}`;
    await p.keyboard.press("Escape");
    return r;
  },
  /** The export window with its choice of quality: pictures of it closed and open, then an export in the one named. */
  quality: async (name) => {
    await p.getByRole("button", { name: "Export", exact: true }).first().click(); await wait(1500); const d = p.getByRole("dialog").first(), row = d.getByRole("button", { name: /^Quality:/ });
    const box = await d.boundingBox(), was = await row.getAttribute("aria-label"); await shot("export-window"); await row.click(); await wait(400); await shot("export-quality"); const all = await d.getByRole("option").allInnerTexts();
    await d.getByRole("option", { name: new RegExp("^" + name) }).click(); await wait(300); await shot("export-chosen"); const size = (await text(d)).match(/[\d.]+ [MG]B/)?.[0];
    await d.getByRole("button", { name: "Export video" }).click(); const t = Date.now(); while (Date.now() - t < 300000 && !(await p.getByRole("button", { name: "Show in folder" }).count()) && !/failed|Couldn/i.test(await text())) await wait(500);
    const end = (await text()).match(/[^|]*(xported|ailed|ouldn)[^|]*/g)?.slice(0, 3).join(";"); await p.keyboard.press("Escape"); return `first ${was}; to choose from: ${all.join(" / ")}; ${name}: ${size}; ${end}; the window ${JSON.stringify(box)}`;
  },
  /** The top bar's button, once the quiet look has found the newer version, in the words of its tooltip. */
  offer: async () => {
    const b = p.getByRole("button", { name: "Update", exact: true }); const t = Date.now(); await b.waitFor({ timeout: 60000 }); await shot("offer-" + ((await p.getByRole("menubar", { name: "Editor" }).count()) ? "editor" : "home"));
    return `there ${Math.round((Date.now() - t) / 1000)} s later: ${await b.getAttribute("title")}; beside it: ${await p.getByRole("button", { name: /^Not now/ }).getAttribute("title")}`;
  },
  /** One press on Update (or Try again), with the server in a mode: all that is said, until it ends. `then`: a button for the end, or Stop. */
  press: async (mode, then) => {
    fs.writeFileSync("C:/upd/mode.txt", mode); const card = p.getByRole("dialog", { name: /^Update to Tomada/ }), seen = [], t0 = Date.now(), say = async () => (await text(card)).replace(/^.*What’s new \| /, "").slice(0, 420), top = () => p.getByRole("button", { name: /^(Update|Updating.*|Update waits|Restart to update|Not updated)$/ }).first().innerText().catch(() => "");
    if (await card.count()) await card.getByRole("button", { name: /^(Try again|Update)$/ }).first().click(); else await p.getByRole("button", { name: /^(Update|Not updated)$/ }).first().click();
    if (await card.count().then(async (n) => n && !(await card.getByRole("progressbar").count()) && (await card.getByRole("button", { name: "Try again" }).count()) && seen.length === 0 && mode !== "none")) await wait(50);
    for (let i = 0; i < 1500; i++) {
      let now; try { now = `[${await top()}] ${await say()}`; } catch { seen.push({ now: "(the app is closed)" }); break; }
      const kind = now.replace(/\d+%/g, "N%"); if (!seen.some((x) => x.kind === kind)) { seen.push({ kind, now }); await shot(`press-${mode}-${seen.length}`).catch(() => {}); }
      if (then === "Stop" && /[1-9]\d%/.test(now)) { await card.getByRole("button", { name: "Stop" }).click(); await wait(1200); seen.push({ now: "after Stop: " + (await say()) }); break; }
      if (then === "leave" && /[1-9]\d?%/.test(now)) break;
      if ((seen.length > 1 || mode === "none") && /Nothing was changed|Restart now/.test(now)) break; await wait(80).catch(() => {});
    }
    return `${mode}, ${Date.now() - t0} ms: ${seen.map((x) => x.now).join(" >> ")}`;
  },
  /** While it downloads: an export begins, and the update waits for it and then asks. */
  exportmeanwhile: async () => {
    await p.keyboard.press("Escape"); await wait(300); await p.getByRole("button", { name: "Export", exact: true }).first().click(); await wait(1000); await p.getByRole("dialog", { name: "Export" }).getByRole("button", { name: "Export video" }).click(); await wait(200); await p.keyboard.press("Escape"); fs.writeFileSync("C:/upd/mode.txt", "good");
    const seen = [], top = p.getByRole("button", { name: /^(Updating.*|Update waits|Restart to update|Not updated)$/ }).first(), card = p.getByRole("dialog", { name: /^Update to Tomada/ });
    for (let i = 0; i < 9000; i++) { const now = (await top.innerText()).replace(/\d+%/, "N%"); if (seen.at(-1) !== now) { seen.push(now); if (/waits/.test(now)) { await top.click(); await wait(500); await shot("waits"); log("small=waits ->", await S.small("waits")); seen.push("card: " + (await text(card)).slice(-150) + ` [Restart now ${(await card.getByRole("button", { name: "Restart now" }).isDisabled()) ? "can’t" : "can"} be pressed]`, now); } } if (/Restart to/.test(now)) break; await wait(100); }
    if (!(await card.count())) await top.click(); await wait(500); await shot("asks"); return seen.join(" >> ") + " >> card: " + (await text(card)).slice(-170);
  },
  /** The page as in the smallest window there is, for a picture. */
  small: async (name) => { await c.send("Emulation.setDeviceMetricsOverride", { width: 1100, height: 700, deviceScaleFactor: 1, mobile: false }); await wait(600); await shot("small-" + name); const over = await p.evaluate(() => { const h = document.querySelector("header"), r = h.getBoundingClientRect(); return [...h.querySelectorAll("button")].filter((b) => { const q = b.getBoundingClientRect(); return q.width && (q.right > innerWidth + 1 || q.left < 0); }).map((b) => b.innerText || b.ariaLabel).join(", ") + (() => {
      // Words and buttons that lie on each other: each one's own box, a line of text by its letters.
      const seen = [...h.querySelectorAll("button, [role=status] *, [class*=text], [class*=percent], [class*=elapsed]")].filter((e) => e.tagName === "BUTTON" || (e.childElementCount === 0 && e.textContent.trim()));
      const box = (e) => { let q; if (e.tagName === "BUTTON") q = e.getBoundingClientRect(); else { const g = document.createRange(); g.selectNodeContents(e); const w = e.getBoundingClientRect(), t = g.getBoundingClientRect(), cut = getComputedStyle(e).overflow !== "visible"; q = cut ? w : t; } return { l: q.left, r: q.right, t: q.top, b: q.bottom, e, n: (e.innerText || e.ariaLabel || "").trim().slice(0, 30) }; };
      const all = seen.map(box).filter((q) => q.r - q.l > 1 && q.b - q.t > 1), hit = [];
      for (const [i, x] of all.entries()) for (const y of all.slice(i + 1)) if (!x.e.contains(y.e) && !y.e.contains(x.e) && Math.min(x.r, y.r) - Math.max(x.l, y.l) > 2 && Math.min(x.b, y.b) - Math.max(x.t, y.t) > 2) hit.push(x.n + " / " + y.n);
      return hit.length ? " WRONG on each other: " + hit.join("; ") : " good  nothing lies on another";
    })() + ` [header ${Math.round(r.width)} wide, needs ${h.scrollWidth}]`; }); await c.send("Emulation.clearDeviceMetricsOverride"); await wait(300); return "outside the window: " + over; },
  /** Someone goes on working while it downloads: it doesn't restart by itself. */
  workon: async () => {
    await p.keyboard.press("Escape"); await wait(200); await blur(); await p.keyboard.press("ArrowRight"); fs.writeFileSync("C:/upd/mode.txt", "good"); const top = p.getByRole("button", { name: /^(Updating.*|Restart to update|Not updated)$/ }).first();
    for (let i = 0; i < 1200 && !/Restart/.test(await top.innerText()); i++) await wait(100); await wait(4000); const still = await top.innerText(); await top.click(); await wait(500); await shot("workon"); return `after 4 s it says "${still}", the app runs on; card: ` + (await text(p.getByRole("dialog", { name: /^Update to Tomada/ }))).slice(-230);
  },
  /** After a press that installs: the app closes, and what is there when it runs again. `press`: a button to press first. */
  comesback: async (name, version, button) => {
    const v = () => ps(`(Get-Item '${A}\\tomada-desktop.exe').VersionInfo.ProductVersion`), was = v(), t0 = Date.now();
    if (button) await p.getByRole("dialog", { name: /^Update to Tomada/ }).getByRole("button", { name: button }).click().catch(() => {});
    let up = 0; for (let i = 0; i < 180 && !up; i++) { await sleep(500); if (v() === version && +ps("(Get-Process tomada-desktop -ea 0 | Measure-Object).Count") > 0) up = Date.now() - t0; }
    if (!up) return `NOT BACK after ${Date.now() - t0} ms: ${v()}, running ${ps("(Get-Process tomada* -ea 0 | % Name) -join ' '")}`;
    ps("Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=New-Object Drawing.Bitmap 1920,1080; [Drawing.Graphics]::FromImage($b).CopyFromScreen(0,0,0,0,$b.Size); $b.Save('C:\\out\\back.png')");
    await sleep(2000); await attach(); const there = await editor().then(() => true, () => false); await wait(3000); await shot("back"); const t = await text(); return `${was} -> ${v()}, back after ${up} ms; a project is open: ${there}, the same: ${t.includes(name)}; ${t.slice(0, 90)}; reopen.txt left: ${fs.existsSync(process.env.APPDATA + "\\dev.tomada.desktop\\reopen.txt")}; an Update button: ${await p.getByRole("button", { name: "Update", exact: true }).count()}`;
  },
  /** Put off: gone, also after the page is loaded anew; Settings has it still. */
  putoff: async () => {
    await p.getByRole("button", { name: /^Not now/ }).click(); await wait(400); const n = () => p.getByRole("button", { name: "Update", exact: true }).count(), gone = await n(); await p.reload(); await wait(5000); const later = await n();
    await p.keyboard.press("Control+,"); await wait(700); const d = p.getByRole("dialog").first(); await d.getByText("About", { exact: true }).first().click(); await wait(500); await shot("settings"); const t = (await text(d.getByRole("region", { name: /^Tomada 0/ }))); await p.keyboard.press("Escape"); return `buttons after "Not now": ${gone}, after a new start of the page: ${later}; in Settings: ${t}`;
  },
  /** In Settings: Update by the browser, what is said, and the file that comes into Downloads. */
  browser: async (file) => {
    await p.keyboard.press("Control+,"); await wait(700); const d = p.getByRole("dialog").first(); await d.getByText("About", { exact: true }).first().click(); await wait(400); const box = d.getByRole("region", { name: /^Tomada 0/ }), D = process.env.USERPROFILE + "\\Downloads"; await box.getByRole("button", { name: "Update" }).click(); await wait(2500); await shot("byhand"); const said = await text(box);
    let got = "nothing"; for (let i = 0; i < 90; i++) { await sleep(1000); const l = fs.existsSync(D) ? fs.readdirSync(D) : []; if (l.length) got = l.join(" "); if (l.includes(file) && !l.some((x) => /crdownload|partial/.test(x))) break; }
    ps("Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=New-Object Drawing.Bitmap 1920,1080; [Drawing.Graphics]::FromImage($b).CopyFromScreen(0,0,0,0,$b.Size); $b.Save('C:\\out\\browser.png')");
    return `${said}; in Downloads: ${got}; its hash ${fs.existsSync(D + "\\" + file) ? ps(`(Get-FileHash '${D}\\${file}').Hash.ToLower()`) : "-"}; the browser: ${ps("(Get-Process msedge,chrome,firefox -ea 0 | ? MainWindowTitle | % { $_.Name + ': ' + $_.MainWindowTitle }) -join '; '")}`;
  },
  opendialog: async () => { await home(); typeInDialog("C:\\Films\\Elsewhere.toma"); await p.getByRole("button", { name: "Open project" }).first().click(); await wait(6000); await editor(); await shot("opendialog"); return (await text()).slice(0, 160); },
  files: async () => { await home(); typeInDialog('"C:\\Films\\media\\n0.mp4" "C:\\Films\\media\\n1.mp4"'); await p.getByRole("button", { name: "Choose files" }).first().click(); await wait(9000); await editor(); await shot("files"); return (await text()).slice(0, 300); },
  damaged: async () => { fs.writeFileSync("C:/Films/notes.toma", "just some words"); await home(); start("C:\\Films\\notes.toma"); await wait(4000); await shot("damaged"); return (await text()).slice(0, 700); },
  effects: async () => {
    await home();
    start("C:\\Films\\fx\\Effect.toma");
    await wait(6000);
    await shot("effects");
    const t = await text();
    const a = p.getByRole("button", { name: /^Allow effects/ });
    const n = await a.count();
    if (n) {
      await a.first().click();
      await wait(8000);
      await shot("effects-allowed");
    }
    return `asked: ${n > 0}; ${t.match(/This project uses effects[^|]*\|[^|]*/)?.[0]}; after: ${/uses effects made/.test(await text()) ? "still asks" : "drawn"}`;
  },
  settings: async () => {
    await p.getByRole("menubar", { name: "Editor" }).getByRole("menuitem").first().click();
    await wait(300);
    await p.getByRole("menuitem", { name: /^Project settings/ }).click();
    await wait(900);
    await shot("projectsettings");
    const t = (await text(p.getByRole("dialog").first())).slice(0, 700);
    await p.keyboard.press("Escape");
    return t;
  },
  killengine: async () => {
    ps("Get-Process tomada-mcp | Stop-Process -Force");
    await wait(4000);
    await shot("engine-gone");
    const t = (await text()).match(/[^|]*(ngine|estart)[^|]*/g)?.slice(0, 5).join(";");
    const r = p.getByRole("button", { name: /Restart/ });
    if (await r.count()) {
      await r.first().click();
      await wait(7000);
    }
    await shot("engine-back");
    return `${t} ## after Restart: ${(await text()).match(/[^|]*(ngine stopped|estart)[^|]*/g)?.join(";") ?? "no message left"}`;
  },
  noengine: async () => {
    fs.renameSync(A + "\\tomada-mcp.exe", A + "\\away.exe");
    start();
    await attach();
    await wait(9000);
    await shot("noengine");
    const t = (await text()).slice(0, 400);
    fs.renameSync(A + "\\away.exe", A + "\\tomada-mcp.exe");
    await p.getByRole("button", { name: /Try again/ }).first().click();
    await wait(9000);
    await shot("noengine-again");
    return `${t} ## Try again: ${(await text()).slice(0, 200)}`;
  },
  previewfails: async () => {
    fs.renameSync(A + "\\ffmpeg.exe", A + "\\ffmpeg-away.exe");
    await blur();
    await p.keyboard.press("Home");
    for (let i = 0; i < 37; i++) await p.keyboard.press("ArrowRight");
    await wait(6000);
    await shot("previewfails");
    const t = (await text()).match(/[^|]*(review|icture)[^|]*/g)?.slice(0, 6).join(";");
    fs.renameSync(A + "\\ffmpeg-away.exe", A + "\\ffmpeg.exe");
    return t;
  },
  about: async () => { await p.keyboard.press("Control+,"); await wait(900); await p.getByRole("dialog").getByText("About", { exact: true }).first().click(); await wait(600); await shot("about"); const t = await text(p.getByRole("dialog").first()); await p.keyboard.press("Escape"); return t.slice(-260); },
  refused: async () => {
    await p.getByRole("menubar", { name: "Editor" }).getByRole("menuitem").first().click();
    await wait(300);
    await p.getByRole("menuitem", { name: /^Project settings/ }).click();
    await wait(900);
    const f = p.getByRole("dialog").getByRole("textbox", { name: /wide|Width/i }).first();
    await f.fill("7");
    await f.press("Tab");
    await wait(500);
    const save = p.getByRole("dialog").getByRole("button", { name: /^Save/ });
    if (await save.isEnabled()) await save.click();
    await wait(1500);
    await shot("refused");
    const t = await text(p.getByRole("dialog").first());
    await p.keyboard.press("Escape");
    await wait(300);
    const d = p.getByRole("button", { name: /^Discard/ });
    if (await d.count()) await d.first().click();
    return t.slice(0, 700);
  },
  /** With the real mouse, from Explorer: a film onto the timeline, one onto Media, a project onto Home. */
  drops: async () => {
    fs.mkdirSync("C:/Films", { recursive: true });
    fs.mkdirSync("C:/Drop", { recursive: true }); fs.copyFileSync("C:/Films/media/n1.mp4", "C:/Drop/Dropped film.mp4"); fs.copyFileSync("C:/Films/Elsewhere.toma", "C:/Drop/Elsewhere.toma");
    const point = async (l, dx = 0.5, dy = 0.5) => { const r = await l.boundingBox(); const s = await p.evaluate(() => [window.screenX, window.screenY, devicePixelRatio]); return [Math.round((s[0] + r.x + r.width * dx) * s[2]), Math.round((s[1] + r.y + r.height * dy) * s[2])]; };
    const drop = (name, [x, y], esc = "") => execSync(`powershell -NoProfile -ExecutionPolicy Bypass -File C:\\in\\drop.ps1 "${name}" ${x} ${y} ${esc}`);
    const out = [];
    const clips = () => p.locator("[data-clip-id]").count();
    const n = await clips();
    const where = await point(p.locator("[data-timeline-scroller]"), 0.75, 0.55);
    drop("Dropped film", where, "esc");
    await wait(2000);
    out.push(`cancelled with Esc: ${n} -> ${await clips()} clips`);
    drop("Dropped film", where);
    fs.copyFileSync("C:/out/dropping.png", `C:/out/${label}-dropping-timeline.png`);
    await wait(5000);
    await shot("dropped-timeline");
    out.push(`on the timeline at ${where}: ${n} -> ${await clips()} clips; ${fs.readFileSync("C:/out/drop.txt", "utf8").trim()}`);
    await home();
    await wait(800);
    drop("Elsewhere", await point(p.locator("body"), 0.6, 0.3));
    await wait(6000);
    await shot("dropped-project");
    out.push(`a project on Home: ${(await text()).slice(0, 90)}`);
    return out.join(" ## ");
  },
  history: async () => {
    await p.getByRole("button", { name: /^(Mute|Unmute) A1$/ }).first().click(); await wait(1500);
    await p.getByRole("button", { name: "History", exact: true }).first().click(); await wait(1500); await shot("history");
    const t = (await text()).match(/History.{0,500}/)?.[0]; await p.getByRole("button", { name: "Close History" }).click(); return t;
  },
  live: async () => {
    const of = () => p.evaluate(() => document.querySelector("canvas[data-live]")?.dataset.live ?? "no canvas"), out = [await of()];
    for (let i = 0; i < 2; i++) { await p.keyboard.press("Control+,"); await wait(700); await p.getByRole("dialog").getByText("General", { exact: true }).first().click(); const w = p.getByRole("switch", { name: "Live preview" }); await w.scrollIntoViewIfNeeded(); const was = await w.getAttribute("aria-checked"); await w.click(); await wait(500); await shot("live-switch-" + i); out.push(`${was} to ${await w.getAttribute("aria-checked")}`); await p.keyboard.press("Escape"); await wait(4000); out.push(await of()); }
    return out.join("; ") + "; log: " + ps("Get-Content $env:LOCALAPPDATA\\dev.tomada.desktop\\logs\\tomada.log -Tail 12 | Out-String").replace(/\s*\n+/g, " | ");
  },
  /** A project's file, as by a double click. */
  file: async (path) => { start(path); await wait(7000); await editor(); await wait(3000); await shot("file-" + path.split("\\").pop().replace(/\W+/g, "-")); return (await text()).slice(0, 160); },
  allow: async () => { const a = p.getByRole("button", { name: /^Allow/ }); if (!(await a.count())) return "nothing asked"; await a.first().click(); await wait(4000); return "allowed"; },
  /** Pictures of single frames, of the film alone, named by their frame. */
  stills: async (dir, frames) => {
    fs.mkdirSync(`C:/out/${dir}`, { recursive: true }); const head = p.locator('[role=slider][aria-label="Playhead"]');
    for (const n of frames.split(",").map(Number)) {
      await head.focus(); await p.keyboard.press("Home"); for (let i = 0; i < Math.floor(n / 30); i++) await p.keyboard.press("PageUp"); for (let i = 0; i < n % 30; i++) await p.keyboard.press("ArrowRight"); await blur(); await wait(1500);
      const f = +(await head.getAttribute("aria-valuenow")), r = await p.locator("[data-stage]").first().boundingBox();
      fs.writeFileSync(`C:/out/${dir}/${f}-${f}.png`, Buffer.from((await c.send("Page.captureScreenshot", { format: "png", clip: { ...r, scale: 1 } })).data, "base64"));
    }
    return p.evaluate(() => "live: " + (document.querySelector("canvas[data-live]")?.dataset.live ?? "no canvas"));
  },
  /** Live preview on or off. */
  preview: async (to) => { await p.keyboard.press("Control+,"); await wait(700); await p.getByRole("dialog").getByText("General", { exact: true }).first().click(); const w = p.getByRole("switch", { name: "Live preview" }); await w.scrollIntoViewIfNeeded(); if ((await w.getAttribute("aria-checked")) !== String(to === "on")) await w.click(); await wait(500); await p.keyboard.press("Escape"); await wait(4000); },
  /** The export where the project keeps it, brought out under a name. */
  bring: async (folder, name) => { const d = folder.replace("DOCS", process.env.USERPROFILE + "\\Documents\\Tomada") + "\\exports"; const f = fs.readdirSync(d).filter((x) => x.endsWith(".mp4")).map((x) => d + "\\" + x).sort((a, b) => fs.statSync(b).mtimeMs - fs.statSync(a).mtimeMs)[0]; fs.copyFileSync(f, `C:/out/${name}.mp4`); return `${f.split("\\").pop()}, ${fs.statSync(f).size} bytes`; },
  /** Plays to the end: how long the picture stood still at most, by the live canvas. */
  through: async () => { await blur(); await p.locator('[role=slider][aria-label="Playhead"]').focus(); await p.keyboard.press("Home"); await blur(); await wait(800); await p.evaluate(() => { const G = WebGL2RenderingContext.prototype, d = G.drawArrays; window.__at = []; G.drawArrays = function (...x) { if (this.canvas.dataset.live !== undefined) window.__at.push(performance.now()); return d.apply(this, x); }; }); await p.keyboard.press("Space"); await wait(9500); await shot("through"); const t = await p.evaluate(() => window.__at); return `${t.length} live pictures, longest pause ${Math.round(Math.max(0, ...t.slice(8).map((x, i) => x - t[i + 7])))} ms, ends at ${await at()}`; },
  /** An agent from outside: the installed engine over MCP, one edit; what lights up and what the line says. */
  agent: async (folder, file) => {
    const root = folder.replace("DOCS", process.env.USERPROFILE + "\\Documents\\Tomada"), e = spawn(A + "\\tomada-mcp.exe", ["--no-app", "--root", root], { stdio: ["pipe", "pipe", "ignore"] }); let buf = "", id = 0; const waits = new Map();
    e.stdout.on("data", (x) => { buf += x; const l = buf.split("\n"); buf = l.pop(); for (const y of l) try { const m = JSON.parse(y); waits.get(m.id)?.(m); } catch {} });
    const rpc = (method, params) => new Promise((done) => { waits.set(++id, done); e.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n"); });
    const call = async (name, args) => { const r = (await rpc("tools/call", { name, arguments: { project: file, ...args } })).result; if (r.isError) throw new Error(r.content[0].text.slice(0, 200)); return r.structuredContent ?? JSON.parse(r.content[0].text); };
    const v = (await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "claude-code", version: "1" } })).result.serverInfo.contract; e.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
    const s = await call("project_status", { detail: "full" }), t = s.state.layers.find((l) => l.kind === "text");
    await call("edit_apply", { expected_revision: s.head_revision, ops: [{ op: "update_text", id: t.id, y: t.y - 40 }] });
    let lit = [], line = ""; for (let i = 0; i < 60 && !lit.length; i++) { await wait(100); [lit, line] = await p.evaluate(() => [[...document.querySelectorAll("[data-agent-lit]")].map((x) => x.closest("[data-layers],[data-clip-id]")?.innerText ?? "?"), document.querySelector("[data-agent-line]")?.innerText ?? ""]); }
    await shot("agent"); e.kill(); return `contract ${v}; lit: ${JSON.stringify(lit)}; line: ${line.replace(/\s*\n+\s*/g, " | ")}`;
  },
  /** A person's hand: the big number from 1,000 to 9,999 parted by spaces, and the fourth word half a second later or so. */
  byhand: async () => {
    const side = p.locator("aside[aria-label='Right panels']"), pick = async (id) => { await p.locator(`[data-layers~="${id}"]`).first().click({ position: { x: 40, y: 10 } }); await wait(400); await p.getByRole("tab", { name: "Properties" }).first().click(); await wait(500); }, out = [];
    await pick("big"); for (const [label, v] of [["From", "1000"], ["To", "9999"]]) { const f = side.getByLabel(label, { exact: true }).first(); await f.fill(v); await f.press("Enter"); await wait(900); out.push(`${label} ${await f.inputValue()}`); }
    const th = side.getByRole("button", { name: /^Thousands/ }); await th.click(); await wait(400); const all = await p.getByRole("option").allInnerTexts(); out.push(all.join(" / ")); await p.getByRole("option").nth(all.length - 1).click(); await wait(900); out.push((await th.innerText()).replace(/\s+/g, " ")); await shot("byhand-number");
    await pick("line"); const z = p.getByRole("slider", { name: /zoom/i }).first(); await z.focus(); for (let i = 0; i < 80 && !(await p.locator('[data-word="3"]').count()); i++) await p.keyboard.press("ArrowRight"); await wait(500);
    const w = await p.locator('[data-word="3"]').first().boundingBox(); await p.mouse.move(w.x + w.width / 2, w.y + w.height / 2); await p.mouse.down(); for (let i = 1; i <= 12; i++) { await p.mouse.move(w.x + w.width / 2 + i * 3, w.y + w.height / 2); await wait(30); } out.push((await p.locator("[role=status]").allInnerTexts()).join(" ").replace(/\s+/g, " ").trim()); await shot("byhand-word"); await p.mouse.up(); await wait(1000);
    return out.join("; ");
  },
  /** Plays from the start and says each quarter of a second what is on screen and how many live pictures came. */
  watch: async () => { await blur(); await p.keyboard.press("Home"); await wait(1200); await p.evaluate(() => { if (!window.__n) { window.__n = { live: 0, any: 0 }; const G = WebGL2RenderingContext.prototype, d = G.drawArrays; G.drawArrays = function (...x) { window.__n.any++; if (this.canvas.dataset.live !== undefined) window.__n.live++; return d.apply(this, x); }; } window.__n.live = window.__n.any = 0; }); await p.keyboard.press("Space"); const out = []; for (let i = 0; i < 34; i++) { await wait(250); out.push(await p.evaluate(() => `${document.querySelector('[role=slider][aria-label="Playhead"]').getAttribute("aria-valuenow")}:${window.__n.live}/${window.__n.any}:${document.querySelector("canvas[data-live]")?.dataset.live}`)); } return out.join(" ") + "; log: " + ps("Get-Content $env:LOCALAPPDATA\\dev.tomada.desktop\\logs\\tomada.log -Tail 14 | Out-String").replace(/\s*\n+/g, " | "); },
  number: async () => { await p.getByText("Count", { exact: false }).count(); const el = p.locator("[data-layers]").first(); await el.click(); await wait(500); await p.getByRole("tab", { name: "Properties" }).first().click(); await wait(800); await shot("properties"); return (await text(p.locator("aside[aria-label='Right panels']"))).slice(0, 420); },
  /** Codex as a person would have it, with a made-up key and the made-up model of model.mjs: before `start`. */
  codex: async (project, id, words) => {
    const h = process.env.USERPROFILE + "\\.codex"; fs.mkdirSync(h, { recursive: true });
    fs.writeFileSync(h + "\\auth.json", '{"auth_mode":"apikey","OPENAI_API_KEY":"sk-made-up"}');
    fs.writeFileSync(h + "\\config.toml", 'openai_base_url = "http://127.0.0.1:8765/v1"\nchatgpt_base_url = "http://127.0.0.1:8765/backend-api"\n');
    spawn("C:\\in\\node.exe", ["C:\\in\\model.mjs", project, id, words], { detached: true, stdio: "ignore" }).unref();
    await sleep(1500);
    return execSync("codex --version", { encoding: "utf8", env: { ...process.env, PATH: "C:\\in\\codex\\bin;" + process.env.PATH } }).trim();
  },
  /** Connects Codex in Settings, then one turn in the chat. */
  chat: async (words) => {
    await p.keyboard.press("Control+,"); await wait(700); await p.getByRole("dialog").getByText(/^(Agent|Chat)$/).first().click(); await wait(500);
    const on = p.getByRole("button", { name: "Connect Codex", exact: true }); if (await on.count()) await on.click();
    await wait(800); await shot("providers"); const state = await text(p.getByRole("dialog").first()); await p.keyboard.press("Escape"); await wait(500);
    const panel = p.locator("aside[aria-label='Right panels']"); await p.getByRole("tab", { name: /^(Agent|Chat)$/ }).first().click(); await wait(2500); await shot("before-chat");
    await panel.getByRole("textbox").last().click(); await p.keyboard.type("Change the words on screen"); await p.keyboard.press("Enter"); const t = Date.now();
    let lit = false; for (let i = 0; i < 400 && !/words on screen are new/.test(await text(panel)); i++) { lit ||= (await p.locator("[data-agent-lit]").count()) > 0; await wait(100); }
    const ms = Date.now() - t; await wait(1500); await shot("chat");
    return `${ms} ms; lit: ${lit}; new words in the app: ${(await text()).includes(words)}; settings: ${state.slice(-260)}; panel: ${(await text(panel)).slice(0, 500)}`;
  },
  /** Settings > About > Check for updates, against the real GitHub. */
  updates: async () => {
    await p.keyboard.press("Control+,"); await wait(700); await p.getByRole("dialog").getByText("About", { exact: true }).first().click(); await wait(500);
    await p.getByRole("button", { name: "Check for updates" }).click(); const d = p.getByRole("dialog").first();
    for (let i = 0; i < 60 && !/Up to date|is out|could|again/i.test(await text(d)); i++) await wait(250);
    await wait(800); await shot("updates"); const t = await text(d); await p.keyboard.press("Escape"); return t.slice(-600);
  },
  /** Settings > About as it will be once `version` is out: GitHub's real answer, with that release put before it. */
  newer: async (version) => {
    await p.route("https://api.github.com/**/releases*", async (r) => { const real = await (await fetch(r.request().url(), { headers: { accept: "application/vnd.github+json" } })).json(); await r.fulfill({ status: 200, headers: { "access-control-allow-origin": "*", "content-type": "application/json" }, body: JSON.stringify([{ ...real[0], tag_name: "v" + version, draft: false, body: `# Tomada ${version}\n\nWhat is new, in a line. And a second one.\n\n## More` }, ...real]) }); });
    await p.keyboard.press("Control+,"); await wait(700); const d = p.getByRole("dialog").first(); await d.getByText("About", { exact: true }).first().click(); await wait(500);
    await p.getByRole("button", { name: "Check for updates" }).click(); for (let i = 0; i < 60 && !/is out|Up to date|could|again/i.test(await text(d)); i++) await wait(250); await wait(800); await shot("newer");
    const box = d.getByRole("region", { name: new RegExp("^Tomada " + version.replaceAll(".", "\\.")) }), t = await text(d), said = (await box.count()) ? `${await text(box)} [buttons: ${(await box.getByRole("button").allInnerTexts()).join(", ")}; links: ${(await box.getByRole("link").allInnerTexts()).join(", ")}]` : "NO BOX";
    await p.keyboard.press("Escape"); await wait(500); await p.unroute("https://api.github.com/**/releases*"); return `${t.match(/Tomada Nightly[^|]*\|[^|]*/)?.[0]}; the box: ${said}; the gear: ${await p.getByRole("button", { name: /^Settings/ }).first().getAttribute("aria-label")}`;
  },
  /** A film as a double-click in Explorer opens it: Explorer starts Tomada, in the film's folder. */
  openby: async (path) => { const how = execSync(`powershell -NoProfile -ExecutionPolicy Bypass -File C:\\in\\dbl.ps1 "${path.replaceAll("/", "\\")}"`, { encoding: "utf8", cwd: "C:\\Windows" }).trim(); await attach(); await editor(); await wait(6000); await shot("openby"); return `${how}; ${(await text()).slice(0, 80)}`; },
  /** A film named without its folder, as from a command line that stands in it. */
  openrel: async (folder, name) => { spawn(A + "\\tomada-desktop.exe", [name], { detached: true, stdio: "ignore", cwd: folder.replaceAll("/", "\\") }).unref(); await attach(); await editor(); await wait(4000); await shot("openrel"); return (await text()).slice(0, 120); },
  /** Import into the film that is open: whether it is in Media, and what its folder holds then. */
  importin: async (file, folder) => {
    await p.getByRole("tab", { name: "Media" }).first().click().catch(() => {}); typeInDialog(file); await p.getByRole("button", { name: "Import", exact: true }).first().click(); await wait(9000); await shot("importin");
    return `in Media: ${(await text()).includes(file.split("\\").pop())}; its media folder: ${fs.readdirSync(folder + "/media").join(" ")}`;
  },
  /** What the marks lying in the film's folder have left. */
  marks: async () => { const f = "C:/out/marks.txt", t = fs.existsSync(f) ? fs.readFileSync(f, "utf8").trim().split(/\s+/) : []; fs.rmSync(f, { force: true }); return t.length ? "STARTED from the film's folder: " + [...new Set(t)].map((k) => `${k} ${t.filter((x) => x === k).length} times`).join(", ") : "nothing from the film's folder was started"; },
  /** What the page's policy blocked since the start. */
  policy: async () => p.evaluate(() => JSON.stringify([...new Set(window.__pol)])),
  /** That the policy is in force: what it must stop, and an engine address on this machine, which it must let through (it answers 404 without CORS). */
  proof: async () => p.evaluate(async () => {
    const n = window.__pol.length, tried = {};
    const go = async (name, f) => { const at = window.__pol.length; let r; try { r = await f(); } catch (e) { r = e.name; } await new Promise((d) => setTimeout(d, 300)); tried[name] = `${r}; ${window.__pol.slice(at).join(" + ") || "not stopped"}`; };
    await go("another site", () => fetch("https://example.com/").then((r) => r.status));
    await go("a picture from another site", () => new Promise((d) => { const i = new Image(); i.onload = () => d("loaded"); i.onerror = () => d("failed"); i.src = "https://example.com/x.png"; }));
    await go("a script in the page", () => { const x = document.createElement("script"); x.textContent = "window.__ran = 1"; document.head.append(x); return window.__ran ? "ran" : "did not run"; });
    await go("eval", () => (0, eval)("1 + 1"));
    await go("an engine address", () => fetch("http://127.0.0.1:8765/x").then((r) => r.status));
    window.__pol.length = n; return JSON.stringify(tried);
  }),
  /** Films/Clear.toma: a text below a video with transparency is picked through it, and an effect tried on that video leaves what is below in the picture. */
  clear: async () => {
    const head = p.locator('[role=slider][aria-label="Playhead"]'), stage = p.locator("[data-stage]").first(), out = [];
    const to = async (n) => { await head.focus(); await p.keyboard.press("Home"); for (let i = 0; i < Math.floor(n / 30); i++) await p.keyboard.press("PageUp"); for (let i = 0; i < n % 30; i++) await p.keyboard.press("ArrowRight"); await blur(); await wait(1800); };
    const film = async (n) => { const r = await stage.boundingBox(); fs.writeFileSync(`C:/out/${label}-${n}.png`, Buffer.from((await c.send("Page.captureScreenshot", { format: "png", clip: { ...r, scale: 1 } })).data, "base64")); };
    for (const [at, id, name] of [[60, "pro", "prores"], [180, "vp9", "vp9"]]) {
      await to(at); await p.keyboard.press("Escape");
      const r = await stage.boundingBox(); await p.mouse.click(r.x + r.width * 0.29, r.y + r.height * 0.51); await wait(700);
      out.push(`${name}: text picked through it: ${await p.locator("[data-layer-box]").count()}`); await film(`picked-${name}`); await p.keyboard.press("Escape");
      await p.locator(`[data-clip-id="${id}"]`).first().click({ position: { x: 30, y: 12 } }); await wait(400);
      if (!(await p.getByRole("button", { name: /^Blur/ }).count())) await p.getByRole("button", { name: "Effects", exact: true }).first().click(); await wait(700);
      await p.getByRole("button", { name: /^Blur/ }).first().click(); await wait(2500); await film(`trying-${name}`); await shot(`trying-${name}-all`);
      out.push(`trying: ${await p.getByRole("button", { name: /^Apply to/ }).count()} Apply`); await p.keyboard.press("Escape"); await wait(500);
    }
    return out.join("; ");
  },
  /** Films/Pair.toma: separate, link again, split at 2 s and undo, by hand. */
  pair: async () => {
    const all = () => p.evaluate(() => [...document.querySelectorAll("[data-clip-id]")].map((e) => (/linked to [a-z ]+/.exec(e.getAttribute("aria-label") ?? "") ?? ["alone"])[0])), out = [], head = p.locator('[role=slider][aria-label="Playhead"]');
    const pick = async () => { await p.keyboard.press("Escape"); await p.locator('[data-clip-id="talk"]').first().click({ position: { x: 40, y: 12 } }); await wait(400); };
    out.push("at first: " + (await all())); await pick(); await p.keyboard.press("Control+l"); await wait(1500); out.push("separated: " + (await all())); await shot("separated");
    await pick(); await p.keyboard.press("Control+l"); await wait(1500); out.push("linked again: " + (await all()));
    if (/alone/.test(out.at(-1))) { await p.locator('[data-clip-id="talk-sound"]').first().click({ modifiers: ["Control"], position: { x: 40, y: 12 } }); await wait(300); await p.keyboard.press("Control+l"); await wait(1500); out.push("with both picked: " + (await all())); }
    await head.focus(); await p.keyboard.press("Home"); await p.keyboard.press("PageUp"); await p.keyboard.press("PageUp"); await pick(); await head.focus(); await p.keyboard.press("Home"); await p.keyboard.press("PageUp"); await p.keyboard.press("PageUp"); await blur(); await p.keyboard.press("Control+k"); await wait(1500);
    out.push("split: " + (await all())); await shot("split"); await blur(); await p.keyboard.press("Control+z"); await wait(1500); out.push("undone: " + (await all())); return out.join("; ");
  },
  /** Captions red with a white outline of 6 px, by hand; the film's picture at one second with live on. */
  caps: async () => {
    await p.locator("[data-cue]").first().click({ position: { x: 20, y: 6 } }); await wait(400); await p.getByRole("tab", { name: "Properties" }).first().click(); await wait(500);
    const side = p.locator("aside[aria-label='Right panels']"), out = [];
    for (const [name, v] of [["Colour", "cc0000"], ["Outline colour", "ffffff"], ["Outline in pixels", "6"]]) { const f = side.getByRole("textbox", { name, exact: true }).first(); await f.fill(v); await f.press("Enter"); await wait(1200); out.push(`${name} ${await f.inputValue()}`); }
    await shot("caps"); return out.join("; ");
  },
  /** A sound whose level follows keys: its line, and what a press on it says. */
  keys: async () => {
    await p.locator('[data-clip-id="tone"]').first().click({ position: { x: 60, y: 8 } }); await wait(500);
    const l = p.locator('[data-gain="keyed"]').first(), r = await l.boundingBox(); const at = await l.evaluate((e) => { const q = e.getPointAtLength(e.getTotalLength() * 0.3), m = e.getScreenCTM(); return [q.x * m.a + m.e, q.y * m.d + m.f]; });
    await p.mouse.move(...at); await p.mouse.down(); await wait(300); const t = await p.getByRole("status").allInnerTexts(); await shot("keys"); await p.mouse.up(); return `${Math.round(r.width)} x ${Math.round(r.height)} px; says: ${t.filter((x) => /Keyframes/.test(x)).join().replace(/\s+/g, " ")}`;
  },
  /** Settings > Monitoring, open for four seconds while the film plays. */
  monitor: async () => {
    await blur(); await p.keyboard.press("Home"); await p.keyboard.press("Space"); await wait(500); await p.keyboard.press("Control+,"); await wait(700); await p.getByRole("dialog").getByText("Monitoring", { exact: true }).first().click(); await wait(4000); await shot("monitor");
    const t = await text(p.getByRole("dialog").first()); await p.keyboard.press("Escape"); return t.slice(0, 900);
  },
  /** Films/Pair.toma by hand: move and trim both, separate, move one, link again at a distance, close and open, an agent moves one of them, and all of it undone. */
  pairs2: async () => {
    const C = '[data-clip-id]', out = [], now = () => p.evaluate(() => { const px = (e) => [Math.round(e.offsetLeft), Math.round(e.offsetWidth)]; return [...document.querySelectorAll("[data-clip-id]")].map((e) => `${e.dataset.clipId} ${px(e).join("+")}${/linked to/.test(e.getAttribute("aria-label") ?? "") ? "" : " alone"}`).join(", "); });
    const say = async (w) => { await wait(1600); out.push(`${w}: ${await now()}`); await shot("pair-" + w.replace(/\W+/g, "-")); };
    const drag = async (sel, fx, dx) => { const r = await p.locator(sel).first().boundingBox(); const [x, y] = [r.x + (typeof fx === "number" ? fx : r.width - 3), r.y + 14]; await p.mouse.move(x, y); await p.mouse.down(); for (let i = 1; i <= 10; i++) { await p.mouse.move(x + (dx * i) / 10, y); await wait(30); } await p.mouse.up(); };
    const pick = async (...ids) => { await p.keyboard.press("Escape"); await p.locator(`[data-clip-id="${ids[0]}"]`).first().click({ position: { x: 40, y: 14 } }); for (const id of ids.slice(1)) await p.locator(`[data-clip-id="${id}"]`).first().click({ position: { x: 40, y: 14 }, modifiers: ["Control"] }); await wait(400); };
    await say("at first"); const first = await now();
    await drag('[data-clip-id="talk"]', 60, 120); await say("moved together");
    await drag('[data-clip-id="talk"]', "end", -90); await say("trimmed together");
    await pick("talk"); await p.keyboard.press("Control+l"); await say("separated");
    await drag('[data-clip-id="talk"]', 60, 70); await say("moved alone");
    await pick("talk", "talk-sound"); await p.keyboard.press("Control+l"); await say("linked at a distance");
    await drag('[data-clip-id="talk"]', 60, -40); await say("moved together again"); { const r = await p.locator('[data-clip-id="talk-sound"] [data-edge="start"]').first().boundingBox(); const [x, y] = [r.x + r.width / 2, r.y + 14]; await p.keyboard.down("Alt"); await p.mouse.move(x, y); await p.mouse.down(); for (let i = 1; i <= 8; i++) { await p.mouse.move(x + i * 8, y); await wait(30); } await p.mouse.up(); await p.keyboard.up("Alt"); } await say("the sound's start alone, with Alt"); const before = await now();
    await home(); await wait(1500); start("C:/Films/Pair.toma"); await wait(5000); await editor(); await wait(2000); await say("closed and opened"); out.push("the same as before closing: " + ((await now()) === before));
    const e = spawn(A + "\\tomada-mcp.exe", ["--no-app", "--root", "C:/Films"], { stdio: ["pipe", "pipe", "ignore"] }); let buf = "", id = 0; const waits = new Map();
    e.stdout.on("data", (x) => { buf += x; const l = buf.split("\n"); buf = l.pop(); for (const y of l) try { const m = JSON.parse(y); waits.get(m.id)?.(m); } catch {} });
    const rpc = (method, params) => new Promise((done) => { waits.set(++id, done); e.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n"); });
    const call = async (name, args) => { const r = (await rpc("tools/call", { name, arguments: { project: "Pair.toma", ...args } })).result; if (r.isError) throw new Error(r.content[0].text.slice(0, 300)); return r.structuredContent ?? JSON.parse(r.content[0].text); };
    await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "claude-code", version: "1" } }); e.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
    const edit = async (op) => call("edit_apply", { expected_revision: (await call("project_status", {})).head_revision, ops: [op] });
    await edit({ op: "move_clip", id: "talk", delta_frames: 15 }); await say("an agent moved the picture");
    // While the agent moves one, a hand holds the other.
    const r = await p.locator('[data-clip-id="talk-sound"]').first().boundingBox(); await p.mouse.move(r.x + 60, r.y + 14); await p.mouse.down(); await p.mouse.move(r.x + 90, r.y + 14); await p.mouse.move(r.x + 100, r.y + 14); await edit({ op: "move_clip", id: "talk", delta_frames: 10 }); await wait(700); await p.mouse.move(r.x + 110, r.y + 14); await p.mouse.up(); await say("both at once");
    out.push("words on screen: " + (await text()).match(/[^|]*(hanged|ouldn|can’t|again)[^|]*/gi)?.slice(0, 4).join(";")); e.kill();
    let n = 0; await blur(); for (; n < 20 && (await now()) !== first; n++) { await p.keyboard.press("Control+z"); await wait(900); }
    await say(`undone in ${n}`); out.push("as at first: " + ((await now()) === first)); return "\r\n     " + out.join("\r\n     ");
  },
  /** What the app sets each sound to while Films/Clear.toma plays, against its level keys: -40 dB, -6 dB at 4 s, and -40 dB at 8 s, the last with the ease "smooth". */
  levels: async () => {
    await p.evaluate(() => { const L = (window.__lv = []), P = AudioParam.prototype, f = P.setTargetAtTime; P.setTargetAtTime = function (v, ...x) { L.push([+document.querySelector('[role=slider][aria-label="Playhead"]').getAttribute("aria-valuenow"), v]); return f.call(this, v, ...x); }; });
    await blur(); await p.keyboard.press("Home"); await wait(500); await p.keyboard.press("Space"); await wait(8800); const l = await p.evaluate(() => window.__lv), want = (s) => (s <= 4 ? -40 + 34 * (s / 4) : -6 - 34 * (((s - 4) / 4) ** 2 * (3 - (2 * (s - 4)) / 4)));
    const own = l.filter(([, v]) => v > 0 && v < 0.99).map(([f, v]) => [f / 30, 20 * Math.log10(v)]); let worst = 0, at = 0; for (const [t, db] of own) { const d = Math.min(...[-1, 0, 1].map((k) => Math.abs(db - want(Math.max(0, t + k / 30))))); if (d > worst) [worst, at] = [d, t]; }
    return `${own.length} settings of ${l.length}; furthest from the keys ${worst.toFixed(2)} dB at ${at.toFixed(2)} s; e.g. ${own.filter((_, i) => i % Math.ceil(own.length / 8) === 0).map(([t, d]) => `${t.toFixed(1)} s ${d.toFixed(1)}`).join(", ")}`;
  },
  /** The engine's mix instead of media elements, on or off, for the plays that follow. Says when the playhead first moved after Play. */
  scheduled: async (to) => {
    await p.evaluate((v) => localStorage.setItem("tomada.scheduledAudio", v), to === "on" ? "1" : "0"); const S = '[role=slider][aria-label="Playhead"]', head = p.locator(S), out = [];
    for (const from of [0, 1, 0]) {
      await head.focus(); await p.keyboard.press("Home"); for (let i = 0; i < from; i++) await p.keyboard.press("PageUp"); await blur(); await wait(1500);
      const t = p.evaluate((S) => new Promise((d) => { const v = () => +document.querySelector(S).getAttribute("aria-valuenow"), a = v(), t0 = performance.now(); let first = 0, last = a, gap = 0, at = t0; const f = () => { const n = v(), t = performance.now(); if (n !== last) { first ||= t - t0; if (first && last !== a) gap = Math.max(gap, t - at); last = n; at = t; } t - t0 > 3000 ? d([Math.round(first), Math.round(gap), n - a]) : requestAnimationFrame(f); }; f(); }), S);
      await p.keyboard.press("Space"); await wait(1200); const route = await p.locator("[data-audio-route]").first().getAttribute("data-audio-route").catch(() => "?"), [first, gap, frames] = await t, on = await p.getByRole("button", { name: /^Pause/ }).count(); if (on) await p.keyboard.press("Space"); out.push(`${route}${on ? "" : " (stopped by itself)"} from ${from} s: moved after ${first} ms, longest stand ${gap} ms, ${frames} frames in 3 s`);
    }
    return out.join("; ") + "; says: " + ((await text()).match(/[^|]*Playback stopped[^|]*/)?.[0] ?? "nothing");
  },
  /** The pair moved half a second and split at two seconds, by hand, and left so. */
  splitkeep: async () => {
    const n = () => p.evaluate(() => [...document.querySelectorAll("[data-clip-id]")].map((e) => `${e.dataset.clipId} ${Math.round(e.offsetLeft)}+${Math.round(e.offsetWidth)}${/linked to/.test(e.getAttribute("aria-label") ?? "") ? " linked" : ""}`).join(", ")), a = await n(), head = p.locator('[role=slider][aria-label="Playhead"]');
    const r = await p.locator('[data-clip-id="talk"]').first().boundingBox(); await p.mouse.move(r.x + 60, r.y + 14); await p.mouse.down(); for (let i = 1; i <= 10; i++) { await p.mouse.move(r.x + 60 + i * 10, r.y + 14); await wait(30); } await p.mouse.up(); await wait(1500); const b = await n();
    await p.locator('[data-clip-id="talk"]').first().click({ position: { x: 40, y: 14 } }); await head.focus(); await p.keyboard.press("Home"); await p.keyboard.press("PageUp"); await p.keyboard.press("PageUp"); await blur(); await p.keyboard.press("Control+k"); await wait(1500); await shot("splitkeep"); return `${a} -> moved: ${b} -> split: ${await n()}`;
  },
  /** Films/Pair.toma (48 kHz) on an output of 44.1 kHz: played through elements first, then its clip at 50 %, 200 % and backwards, and as filmed again. What sounds, by which route, and how playback starts. */
  speed: async (live) => {
    const S = '[role=slider][aria-label="Playhead"]', head = p.locator(S), side = p.locator("aside[aria-label='Right panels']"), out = [];
    out.push("this output runs at " + (await p.evaluate(() => { const c = new AudioContext(), r = c.sampleRate; c.close(); return r; })) + " Hz"); await p.evaluate(() => { if (window.__ac) return; const A = window.AudioContext, L = (window.__ac = { made: [], runs: [] }); window.AudioContext = class extends A { constructor(o) { super({ sampleRate: 44100, ...(o ?? {}) }); L.made.push(this); } }; const f = AudioBufferSourceNode.prototype.start; AudioBufferSourceNode.prototype.start = function (...x) { let m = 0; const d = this.buffer?.getChannelData(0) ?? []; for (let i = 0; i < d.length; i += 7) m = Math.max(m, Math.abs(d[i])); L.runs.push([+(this.buffer?.duration ?? 0).toFixed(3), +m.toFixed(3)]); return f.apply(this, x); }; });
    const play = async (what, during) => {
      await head.focus(); await p.keyboard.press("Home"); await blur(); await wait(1500); await p.evaluate(() => (__ac.runs.length = 0));
      const t = p.evaluate((S) => new Promise((d) => { const v = () => +document.querySelector(S).getAttribute("aria-valuenow"), a = v(), t0 = performance.now(), gaps = []; let first = 0, last = a, at = t0; const f = () => { const n = v(), t = performance.now(); if (n !== last) { if (first && t - at > 100) gaps.push([Math.round(t - at), +((at - t0) / 1000).toFixed(1)]); first ||= t - t0; last = n; at = t; } t - t0 > 3500 ? d([Math.round(first), gaps, n - a]) : requestAnimationFrame(f); }; f(); }), S);
      await p.keyboard.press("Space"); await wait(1500); const route = await p.locator("[data-audio-route]").first().getAttribute("data-audio-route"); if (during) await during(); const [first, gaps, frames] = await t, on = await p.getByRole("button", { name: /^Pause/ }).count(); if (on) await p.keyboard.press("Space");
      const a = await p.evaluate(() => ({ made: __ac.made.map((c) => `${c.sampleRate} ${c.state}`), n: __ac.runs.length, sec: +__ac.runs.reduce((x, r) => x + r[0], 0).toFixed(2), peak: Math.max(0, ...__ac.runs.map((r) => r[1])) }));
      out.push(`${what}: ${route}; moved after ${first} ms; stands over 100 ms [ms, at s] ${JSON.stringify(gaps)}; ${frames} frames in 3.5 s${on ? "" : "; stopped by itself"}; mixed sound ${a.n} windows, ${a.sec} s, peak ${a.peak}; contexts ${a.made.join(", ")}; says: ${(await text()).match(/[^|]*(can’t be played here|Playback stopped)[^|]*/)?.[0] ?? "nothing"}`);
    };
    const to = async (v) => { await p.locator('[data-clip-id="talk"]').first().click({ position: { x: 40, y: 14 } }); await wait(300); await p.getByRole("tab", { name: "Properties" }).first().click(); await wait(500); const f = side.getByRole("textbox", { name: "Speed in percent" }).first(); if (!(await f.count())) { await side.getByRole("button", { name: /^Speed/ }).first().click(); await wait(400); } await f.fill(v); await f.press("Enter"); await wait(2500); };
    await play("as filmed, first"); await to("50"); await shot(`speed-50-${live}`); await play("50 %, first play"); await play("50 %, again"); await play("50 %, the film's sound muted and heard again while it plays, two edits", async () => { for (const n of ["Mute A1", "Unmute A1"]) { await p.getByRole("button", { name: n, exact: true }).first().click(); await wait(700); } await blur(); }); await play("50 %, live after the edits"); await p.keyboard.press("Control+z"); await wait(900); await p.keyboard.press("Control+z"); await wait(900);
    await p.keyboard.press("Control+z"); await wait(1500); await to("200"); await play("200 %"); await side.getByRole("switch", { name: "Play backwards" }).first().click(); await wait(3000); await play("200 % backwards"); await shot(`speed-back-${live}`); await side.getByRole("switch", { name: "Play backwards" }).first().click(); await wait(1500); await to("100"); await play("as filmed again");
    return "\r\n     " + out.join("\r\n     ");
  },
  /** The release server of the test builds (upd.mjs). */
  server: async () => { fs.writeFileSync("C:/out/mode.txt", "good"); spawn("C:\\in\\node.exe", ["C:\\in\\upd.mjs"], { detached: true, stdio: "ignore" }).unref(); await sleep(1500); return fs.readFileSync("C:/out/upd.txt", "utf8").trim(); },
  /** Settings > About with the server in a mode: what the page says from Update on. `then`: a button to press once it is ready or under way. */
  tryupdate: async (mode, then) => {
    fs.writeFileSync("C:/out/mode.txt", mode); const d = p.getByRole("dialog").first(), box = d.getByRole("region", { name: /^Tomada 0/ }), t0 = Date.now(), seen = [];
    if (!(await d.count())) { await p.keyboard.press("Control+,"); await wait(700); } await d.getByText("About", { exact: true }).first().click(); await wait(400); if (!(await box.count())) { await p.getByRole("button", { name: "Check for updates" }).click(); await box.waitFor({ timeout: 15000 }); }
    await box.getByRole("button", { name: /^(Update|Try again)$/ }).first().click();
    for (let i = 0; i < 600; i++) { const now = (await text(box)).replace(/^.*?\| /, "").slice(0, 330), kind = now.replace(/\d+%/, "N%"); if (!seen.some((x) => x.kind === kind)) { seen.push({ kind, now }); await shot(`upd-${mode}-${seen.length}`); } if (then === "Stop" && /[1-9]\d%/.test(now)) { await box.getByRole("button", { name: "Stop" }).click(); await wait(1200); seen.push({ now: "after Stop: " + (await text(box)).slice(0, 200) }); break; } if (/Ready to install|Try again|can’t be installed|isn’t the file/.test(now)) break; await wait(100); }
    const out = `${mode}, ${Date.now() - t0} ms: ${seen.map((x) => x.now).join(" >> ")}`; if (then && then !== "Stop") { await box.getByRole("button", { name: then }).click(); await wait(6000); await shot(`upd-${mode}-then`); return out + ` >> ${then}: ` + (await text(box)).slice(0, 420); } return out;
  },
  /** With an update ready: an export begins, and the update waits for it. */
  whileexport: async () => {
    await p.keyboard.press("Escape"); await wait(400); await p.getByRole("button", { name: "Export", exact: true }).first().click(); await wait(1200); await p.getByRole("dialog").getByRole("button", { name: /^Export/ }).last().click(); await wait(150); await p.keyboard.press("Escape"); await p.keyboard.press("Control+,"); await wait(250); const d = p.getByRole("dialog").first(); await d.getByText("About", { exact: true }).first().click(); const box = d.getByRole("region", { name: /^Tomada 0/ }), said = [];
    for (let i = 0; i < 200; i++) { const b = box.getByRole("button", { name: "Install and restart" }), now = `${(await text(box)).replace(/^.*?\| /, "").slice(0, 130)} [${(await b.isDisabled()) ? "can’t be pressed" : "can be pressed"}]`; if (said.at(-1) !== now) said.push(now); if (said.length > 1 && /can be pressed/.test(now)) break; await wait(100); } await shot("upd-export"); return said.join(" >> ");
  },
  /** Install and restart, with an agent's engine from outside running: what comes back. */
  takeupdate: async (folder, file) => {
    const e = spawn(A + "\\tomada-mcp.exe", ["--no-app", "--root", folder], { stdio: ["pipe", "pipe", "ignore"] }); let buf = "", id = 0, ended = null; const waits = new Map(); e.on("exit", (c) => (ended = c));
    e.stdout.on("data", (x) => { buf += x; const l = buf.split("\n"); buf = l.pop(); for (const y of l) try { const m = JSON.parse(y); waits.get(m.id)?.(m); } catch {} }); const rpc = (method, params) => Promise.race([new Promise((done) => { waits.set(++id, done); e.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n"); }), sleep(8000).then(() => ({ late: true }))]);
    await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "claude-code", version: "1" } }); e.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
    const v = () => ps(`(Get-Item '${A}\\tomada-desktop.exe').VersionInfo.ProductVersion`), was = v(), hash = () => ps(`(Get-FileHash '${A}\\tomada-mcp.exe').Hash.Substring(0,8)`), h0 = hash();
    const t0 = Date.now(); await p.getByRole("dialog").first().getByRole("button", { name: /^(Install and restart|Try again)$/ }).first().click().catch(() => {}); await sleep(3000); ps("Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=New-Object Drawing.Bitmap 1920,1080; [Drawing.Graphics]::FromImage($b).CopyFromScreen(0,0,0,0,$b.Size); $b.Save('C:\\out\\during.png')");
    let up = 0; for (let i = 0; i < 90 && !up; i++) { await sleep(500); if (v() === "0.5.0" && +ps("(Get-Process tomada-desktop -ea 0 | Measure-Object).Count") > 0) up = Date.now() - t0; }
    await sleep(2000); await attach(); await editor().catch(() => {}); await wait(3000); await shot("upd-after"); const s = await rpc("tools/call", { name: "project_status", arguments: { project: file } });
    const back = ps("[int]((Get-Process tomada-desktop | Select-Object -First 1).StartTime.ToUniversalTime() - [datetime]'1970-01-01').TotalSeconds"); up = `${Math.round(+back - t0 / 1000)} s until it ran again,`; const files = fs.readdirSync(A).filter((f) => /\.(tmp|exe)$/.test(f)).join(" "), out = `${was} -> ${v()}, ${up} the engine ${h0} -> ${hash()}; on screen: ${(await text()).slice(0, 110)}; the engine from outside: ${ended === null ? "runs on" : "ended " + ended}, ${s.late ? "no answer" : s.result?.isError ? s.result.content[0].text.slice(0, 120) : "answers"}; files: ${files}; ${await stored()}`; e.kill(); return out;
  },
  /** Install and restart while Windows forbids it: what the page says, and that the app and its version are as before. */
  pressinstall: async () => {
    const box = p.getByRole("dialog").first().getByRole("region", { name: /^Tomada 0/ }); await box.getByRole("button", { name: /^(Install and restart|Try again)$/ }).first().click(); await wait(6000); await shot("upd-refused");
    return (await text(box)).slice(0, 460) + ` [${ps(`(Get-Item '${A}\\tomada-desktop.exe').VersionInfo.ProductVersion`)}; app ${ps("(Get-Process tomada-desktop -ea 0 | Measure-Object).Count")} running]`;
  },
  /** A project whose folder and name aren't ASCII: opened, then the update, then whether it is open again. */
  umlaut: async () => {
    const dir = "C:\\Filme für Übermorgen\\映画 – één", file = `${dir}\\Größe 東京.toma`; fs.mkdirSync(dir + "\\media", { recursive: true }); fs.copyFileSync("C:/Films/Texts.toma", file); for (const f of fs.readdirSync("C:/Films/media")) fs.copyFileSync("C:/Films/media/" + f, dir + "\\media\\" + f);
    start(file); await wait(7000); await editor(); await wait(2000); await shot("umlaut"); const shown = () => { const d = process.env.APPDATA + "\\Tomada\\sessions"; return fs.existsSync(d) ? fs.readdirSync(d).map((f) => { try { return JSON.parse(fs.readFileSync(d + "\\" + f, "utf8")).projects.map((x) => x.path).join(); } catch { return "?"; } }).join(" | ") : "no sessions"; };
    const before = shown(), a = await S.tryupdate("good"), b = await S.takeupdate(dir, "Größe 東京.toma"); return `open before: ${before}\r\n     ${a}\r\n     ${b}\r\n     open after: ${shown()}; reopen.txt left: ${fs.readdirSync(process.env.APPDATA + "\\dev.tomada.desktop").includes("reopen.txt")}`;
  },
  /** An agent's engine and one of its ffmpegs from the installed folder, which go on after this step. */
  outside: async () => {
    const pids = [spawn("C:\\in\\node.exe", ["-e", `const e=require('child_process').spawn(${JSON.stringify(A + "\\tomada-mcp.exe")},['--no-app','--root','C:/Films'],{stdio:['pipe','pipe','ignore']});e.stdin.write(JSON.stringify({jsonrpc:'2.0',id:1,method:'initialize',params:{protocolVersion:'2025-06-18',capabilities:{},clientInfo:{name:'x',version:'1'}}})+'\\n');let b='';e.stdout.on('data',d=>{b+=d;require('fs').writeFileSync('C:/out/outside.txt',b)});e.on('exit',c=>require('fs').appendFileSync('C:/out/outside.txt',' ENDED '+c));setInterval(()=>{if(require('fs').existsSync('C:/out/ask')){require('fs').unlinkSync('C:/out/ask');e.stdin.write(JSON.stringify({jsonrpc:'2.0',id:2,method:'tools/call',params:{name:'project_status',arguments:{project:'Texts.toma'}}})+'\\n')}if(require('fs').existsSync('C:/out/end')){e.kill();process.exit()}},300)`], { detached: true, stdio: "ignore" }), spawn(A + "\\ffmpeg.exe", ["-v", "error", "-re", "-f", "lavfi", "-i", "testsrc=size=64x64:rate=5", "-t", "900", "-f", "null", "-"], { detached: true, stdio: "ignore" })];
    pids.forEach((x) => x.unref()); await sleep(3000); return ps("Get-Process tomada-mcp,ffmpeg -ea 0 | % { $_.Name + ' ' + $_.Id }").replace(/\s+/g, " ") + "; " + fs.readFileSync("C:/out/outside.txt", "utf8").slice(0, 60);
  },
  /** After an install over them: what runs on, whether it answers, and what is in the folder. */
  outsidesays: async () => { fs.writeFileSync("C:/out/outside.txt", ""); fs.writeFileSync("C:/out/ask", ""); await sleep(5000); const t = fs.readFileSync("C:/out/outside.txt", "utf8"); return `${ps("Get-Process tomada-mcp,ffmpeg,ns* -ea 0 | % { $_.Name + ' ' + $_.Id }").replace(/\s+/g, " ")}; answers: ${/head_revision/.test(t)} ${t.slice(0, 40)}; folder: ${fs.readdirSync(A).join(" ")}; engine ${ps(`& '${A}\\tomada-mcp.exe' --version`).slice(0, 40)}`; },
  /** Uninstalls quietly; `ended`: once what ran from the folder has ended. */
  uninstall: async (when) => {
    if (when === "ended") { fs.writeFileSync("C:/out/end", ""); ps("Get-Process ffmpeg,tomada-mcp,ns* -ea 0 | Stop-Process -Force"); await sleep(2000); }
    const u = fs.existsSync(A + "\\uninstall.exe"); if (u) { ps(`Start-Process '${A}\\uninstall.exe' -ArgumentList '/S' -Wait`); await sleep(6000); } return `uninstaller ${u ? "ran" : "is not there"}; left: ${fs.existsSync(A) ? fs.readdirSync(A).join(" ") || "an empty folder" : "nothing"}; projects: ${fs.existsSync("C:/Films/Texts.toma")}`;
  },
  /** Plays the film from `from` for `sec` seconds: when it moves, and every time it stands still for over 100 ms. */
  mixplay: async (from, sec) => {
    const S = '[role=slider][aria-label="Playhead"]', head = p.locator(S); await head.focus(); await p.keyboard.press("Home"); for (let i = 0; i < +from; i++) await p.keyboard.press("PageUp"); await blur(); await wait(3000);
    const t = p.evaluate(([S, ms]) => new Promise((d) => { const v = () => +document.querySelector(S).getAttribute("aria-valuenow"), a = v(), t0 = performance.now(), gaps = []; let first = 0, last = a, at = t0; const f = () => { const n = v(), t = performance.now(); if (n !== last) { if (first && t - at > 100) gaps.push([Math.round(t - at), +(last / 30).toFixed(1)]); first ||= t - t0; last = n; at = t; } t - t0 > ms ? d([Math.round(first), gaps, n - a]) : requestAnimationFrame(f); }; f(); }), [S, +sec * 1000]);
    await p.keyboard.press("Space"); await wait(1500); const route = await p.locator("[data-audio-route]").first().getAttribute("data-audio-route"), [first, gaps, frames] = await t; if (await p.getByRole("button", { name: /^Pause/ }).count()) await p.keyboard.press("Space"); const ms = gaps.map((g) => g[0]);
    return `${route}; moves after ${first} ms; ${frames} of ${sec * 30} frames in ${sec} s; stands over 100 ms: ${gaps.length}, together ${ms.reduce((a, b) => a + b, 0)} ms, longest ${Math.max(0, ...ms)} ms; [ms, at s] ${JSON.stringify(gaps.slice(0, 24))}; says: ${(await text()).match(/[^|]*(can’t be played here|Playback stopped)[^|]*/)?.[0] ?? "nothing"}`;
  },
  /** Films/real/Parts.toma: the first group hidden and shown, moved and undone. What is lit on stage and what sounds, by the app's own levels. */
  parts: async (live) => {
    const out = [], bar = (n) => p.locator(`[data-part-bar="${n}"]`).first(), stage = p.locator("[data-stage]").first(), head = p.locator('[role=slider][aria-label="Playhead"]');
    await p.evaluate(() => { if (window.__lv) return; const L = (window.__lv = []), P = AudioParam.prototype, f = P.setTargetAtTime; P.setTargetAtTime = function (v, ...x) { L.push(v); return f.call(this, v, ...x); }; });
    const look = async (n) => { await head.focus(); await p.keyboard.press("Home"); for (let i = 0; i < 8; i++) await p.keyboard.press("PageUp"); await blur(); await wait(2500); const r = await stage.boundingBox(); fs.writeFileSync(`C:/out/${label}-${n}-${live}.png`, Buffer.from((await c.send("Page.captureScreenshot", { format: "png", clip: { ...r, scale: 1 } })).data, "base64")); await p.evaluate(() => (__lv.length = 0)); await p.keyboard.press("Space"); await wait(2500); await p.keyboard.press("Space"); const l = await p.evaluate(() => __lv); out.push(`${n}: loudest level set ${Math.max(0, ...l.filter((v) => v < 5)).toFixed(3)} of ${l.length}, playing sounds ${await p.evaluate(() => [...document.querySelectorAll("audio,video")].filter((e) => e.currentSrc && !e.muted && e.volume > 0).length)}`); };
    const menu = async (n, item) => { await bar(n).click({ button: "right" }); await wait(400); await p.getByRole("menuitem", { name: item }).first().click(); await wait(2500); };
    const say = async () => (await p.evaluate(() => [...document.querySelectorAll("[data-part-bar]")].map((e) => e.getAttribute("aria-label")))).join(" / ");
    if (/opening[^/]*hidden/.test(await say())) await menu("the opening", /^Show/); out.push(await say()); await look("shown"); await menu("the opening", /^Hide/); out.push(await say()); await shot(`parts-hidden-${live}`); await look("hidden"); await menu("the opening", /^Show/); await look("shown-again");
    if (live === "live") { const r = await bar("the end").boundingBox(); await p.mouse.move(r.x + r.width / 2, r.y + r.height / 2); await p.mouse.down(); for (let i = 1; i <= 10; i++) { await p.mouse.move(r.x + r.width / 2 + i * 12, r.y + r.height / 2); await wait(40); } await shot("parts-moving"); await p.mouse.up(); await wait(2500); out.push("moved: " + (await say()) + "; says " + ((await text()).match(/[^|]*(Moved|can’t|couldn)[^|]*/)?.[0] ?? "nothing")); await blur(); await p.keyboard.press("Control+z"); await wait(2000); out.push("undone: " + (await say())); }
    return "\r\n     " + out.join("\r\n     ");
  },
  /** A clip before the first group at half its speed, by Properties, the later ones moving along. */
  pushspeed: async () => {
    const say = async () => (await p.evaluate(() => [...document.querySelectorAll("[data-part-bar]")].map((e) => e.getAttribute("aria-label")))).join(" / "), a = await say(), side = p.locator("aside[aria-label='Right panels']"), id = await p.evaluate(() => { const l = [...document.querySelectorAll("[data-clip-id]")].map((e) => [e.dataset.clipId, e.getBoundingClientRect()]).filter(([, r]) => r.width > 20).sort((x, y) => x[1].left - y[1].left); return l[0][0]; });
    await p.locator(`[data-clip-id="${id}"]`).first().click({ position: { x: 8, y: 10 } }); await wait(500); await p.getByRole("tab", { name: "Properties" }).first().click(); await wait(500); const f = side.getByRole("textbox", { name: "Speed in percent" }).first(); if (!(await f.count())) { await side.getByRole("button", { name: /^Speed/ }).first().click(); await wait(400); } await shot("pushspeed-before"); await f.fill("50"); await f.press("Enter"); await wait(4000); await shot("pushspeed"); const b = await say(); const says = (await text()).match(/Saved \| ([^|]*)/)?.[1]; await blur(); await p.keyboard.press("Control+z"); await wait(2500); return `${id}: ${a} -> ${b}; says ${says}; undone: ${(await say()) === a}`;
  },
  /** Films/real/Many.toma: how the page moves while a group and a clip are dragged about for three seconds each, and while it scrolls. */
  many: async () => {
    const out = [`${await p.locator("[data-clip-id]").count()} clips and ${await p.locator("[data-part-bar]").count()} groups drawn`], frames = (ms) => p.evaluate((ms) => new Promise((d) => { const l = []; let a = performance.now(); const t0 = a, f = (t) => { l.push(t - a); a = t; t - t0 > ms ? d(l) : requestAnimationFrame(f); }; requestAnimationFrame(f); }), ms), tell = (l) => { l = l.slice(2).sort((x, y) => x - y); return `frame ${l[l.length >> 1].toFixed(1)} ms in the middle, ${l[Math.floor(l.length * 0.95)].toFixed(1)} at 95 of 100, worst ${l.at(-1).toFixed(0)}, over 50 ms ${l.filter((x) => x > 50).length} of ${l.length}`; };
    for (const [what, sel] of [["a group", '[data-part-bar="part 4"]'], ["a clip", '[data-clip-id="c41"]']]) { const r = await p.locator(sel).first().boundingBox(), y = r.y + Math.min(14, r.height / 2), x0 = r.x + r.width / 2; await p.mouse.move(x0, y); await p.mouse.down(); await p.mouse.move(x0 + 8, y); const t = frames(3000); for (let i = 0; i < 70; i++) { await p.mouse.move(x0 + 60 * Math.sin(i / 7), y); await wait(30); } out.push(`dragging ${what}: ${tell(await t)}`); await p.keyboard.press("Escape"); await p.mouse.up(); await wait(1200); }
    const u = await p.evaluate(() => [...document.querySelectorAll("[data-part-bar]")].length); await shot("many"); return out.join("; ") + `; groups after: ${u}`;
  },
  /** The first group hidden or shown, by its menu. */
  partto: async (to) => { const b = p.locator('[data-part-bar="the opening"]').first(), hid = async () => /hidden/.test(await b.getAttribute("aria-label")); if ((await hid()) !== (to === "hidden")) { await b.click({ button: "right" }); await wait(400); await p.getByRole("menuitem", { name: to === "hidden" ? /^Hide/ : /^Show/ }).first().click(); await wait(2500); } return b.getAttribute("aria-label"); },
  /** The app's own log, brought out whole. */
  keeplog: async () => { const f = process.env.LOCALAPPDATA + "\\dev.tomada.desktop\\logs\\tomada.log"; fs.copyFileSync(f, `C:/out/${label}-tomada.log`); return fs.statSync(f).size + " bytes"; },
  /** Films/real/Before.toma: the clip before the group at half its speed, by Properties, then one undo: where everything lies. */
  beforegroup: async () => {
    const say = () => p.evaluate(() => { const S = document.querySelector("[data-timeline-scroller]"), W = document.querySelector('[data-clip-id="second"]').offsetWidth / 6; const at = (e) => (e.getBoundingClientRect().left - document.querySelector('[data-clip-id="first"]').getBoundingClientRect().left) / W, o = []; for (const e of document.querySelectorAll("[data-clip-id],[data-layers],[data-cue],[data-part-bar]")) o.push(`${e.dataset.clipId ?? e.dataset.layers ?? e.dataset.cue ?? e.dataset.partBar} ${at(e).toFixed(2)}+${(e.getBoundingClientRect().width / W).toFixed(2)}`); return o.sort().join(", "); });
    const a = await say(), side = p.locator("aside[aria-label='Right panels']"); await p.locator('[data-clip-id="first"]').first().click({ position: { x: 40, y: 14 } }); await wait(500); await p.getByRole("tab", { name: "Properties" }).first().click(); await wait(500); const f = side.getByRole("textbox", { name: "Speed in percent" }).first(); if (!(await f.count())) { await side.getByRole("button", { name: /^Speed/ }).first().click(); await wait(400); } await f.fill("50"); await f.press("Enter"); await wait(3000); await shot("beforegroup"); const b = await say(); await blur(); await p.keyboard.press("Control+z"); await wait(2500); const z = await say(); return `${a}\r\n     at 50 %: ${b}\r\n     one undo, as before: ${z === a}`;
  },
  /** In Windows Sandbox only: no Documents\Tomada and nothing of Tomada's own yet, as on a first start. */
  nofolder: async () => {
    if (process.env.USERNAME !== "WDAGUtilityAccount" && !process.env.GITHUB_ACTIONS) throw new Error("only in Windows Sandbox");
    const d = process.env.USERPROFILE + "\\Documents\\Tomada"; fs.rmSync(d, { recursive: true, force: true }); return `${d} there: ${fs.existsSync(d)}`;
  },
  /** The second drive of drive.ps1, or a letter for a folder where Windows gives none. */
  drive: async () => { let how = "a real drive"; if (!fs.existsSync("E:\\")) { fs.mkdirSync("C:\\Second", { recursive: true }); execSync("subst E: C:\\Second"); how = "a letter for C:\\Second"; } fs.mkdirSync("E:\\My films", { recursive: true }); return how; },
  /** New project as it opens: what Save in says, then made with the name given. */
  makefirst: async (name) => {
    await home(); await p.locator("#home-new-project").click(); await wait(1500); const d = p.getByRole("dialog").first(); await shot("savein"); const t = await text(d), bad = await d.getByRole("alert").count();
    await d.getByRole("textbox", { name: "Name" }).fill(name); await wait(800); const bad2 = await d.getByRole("alert").count(); await d.getByRole("button", { name: "Create project" }).click(); await wait(5000); await shot("made-" + name);
    const f = `${process.env.USERPROFILE}\\Documents\\Tomada\\${name}.toma`; return `warnings ${bad}, with a name ${bad2}; made in the usual folder: ${fs.existsSync(f)}; dialog gone: ${!(await p.getByRole("dialog").count())}; it said: ${t}`;
  },
  /** New project in E:\My films: Cancel in Windows' window first, then that folder; `always`: with the tick. */
  makethere: async (name, always) => {
    await home(); await p.locator("#home-new-project").click(); await wait(1500); const d = p.getByRole("dialog").first(), place = d.getByRole("group", { name: "Save in" }), out = [], there = "E:\\My films";
const pick = (to) => execSync(`powershell -NoProfile -ExecutionPolicy Bypass -File C:\\in\\pick.ps1 "${to}"`, { encoding: "utf8" }).trim().replace(/\s*\r?\n\s*/g, ", ");
    const said = () => text(d), open = () => place.getByRole("button", { name: "Choose folder…" }).click();
    await d.getByRole("textbox", { name: "Name" }).fill(name); await wait(600); const before = await said();
    await open(); await wait(500); out.push(pick("CANCEL")); await wait(1200); out.push(`Cancel changes nothing: ${before === (await said())}, dialog still there: ${(await d.count()) === 1}, name kept: ${(await d.getByRole("textbox", { name: "Name" }).inputValue()) === name}`);
    await open(); await wait(500); out.push(pick(there)); await wait(1500);
    await shot("picked-" + name); const now = await said(); out.push(`shows the folder: ${now.includes(there)}, warnings ${await d.getByRole("alert").count()}, tick offered: ${await d.getByRole("checkbox").count()}`);
    if (!now.includes(there)) throw new Error(out.join("; ") + "; " + now);
    if (always) await d.getByRole("checkbox").check();
    await d.getByRole("button", { name: "Create project" }).click(); await wait(5000); await shot("made-" + name);
    await wait(500); return `${out.join("; ")}; made there: ${fs.existsSync(`${there}\\${name}.toma`)}; also in the usual folder: ${fs.existsSync(`${process.env.USERPROFILE}\\Documents\\Tomada\\${name}.toma`)}`;
  },
  /** What Save in shows for the next new project, then Cancel. */
  savein: async () => { await home(); await p.locator("#home-new-project").click(); await wait(1500); const d = p.getByRole("dialog").first(); const t = await text(d.getByRole("group", { name: "Save in" }).locator("..")), bad = await d.getByRole("alert").count(); await shot("savein-next"); await d.getByRole("button", { name: "Cancel" }).click(); return `${t}; warnings ${bad}`; },
  /** Import in the open project, by Windows' window, then the file on the timeline. */
  importhere: async (file) => {
    await p.getByRole("tab", { name: "Media" }).first().click().catch(() => {}); typeInDialog(file); await p.getByRole("button", { name: "Import", exact: true }).first().click(); await wait(9000); await shot("imported");
    return `${(await text()).includes(file.split("\\").pop())}; E:\\My films: ${fs.readdirSync("E:\\My films", { recursive: true }).join(" ").slice(0, 400)}`;
  },
  /** From Recent, by its name. */
  recent: async (name) => { await home(); const big = p.getByRole("region", { name: "Last project" }); await shot("recent"); const list = await text(); if ((await big.count()) && (await text(big)).includes(name)) await big.getByRole("button", { name: "Continue" }).click(); else await p.getByRole("list", { name: "Recent projects" }).getByRole("button").filter({ hasText: name }).first().click(); await wait(6000); await shot("reopened-" + name); return `${list.slice(0, 300)} => ${(await text()).slice(0, 200)}`; },
  /** An agent outside, with an engine of its own on E:\My films: the imported video on the timeline and words over it, while the project is open here. */
  outsideadds: async (project, id, words) => {
    const e = spawn(A + "\\tomada-mcp.exe", ["--no-app", "--root", "E:\\My films"], { stdio: ["pipe", "pipe", "ignore"] }); let k = 0, buf = ""; const waiting = new Map();
    e.stdout.on("data", (d) => { buf += d; for (let i; (i = buf.indexOf("\n")) >= 0; buf = buf.slice(i + 1)) { const m = JSON.parse(buf.slice(0, i)); waiting.get(m.id)?.(m); } });
    const rpc = (method, params) => new Promise((ok, no) => { waiting.set(++k, ok); setTimeout(() => no(new Error(method + " took too long")), 60000); e.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: k, method, params }) + "\n"); });
    const call = async (name, args) => { const r = (await rpc("tools/call", { name, arguments: { project, ...args } })).result; if (!r || r.isError) throw new Error(`${name}: ${r?.content[0].text}`); return r.structuredContent ?? JSON.parse(r.content[0].text); };
    try {
      await rpc("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "outside", version: "1" } }); e.stdin.write('{"jsonrpc":"2.0","method":"notifications/initialized"}\n');
      const font = (await call("asset_import", { path: "DM Sans 700", kind: "font" })).hash, s = await call("project_status", { detail: "full" });
      await call("edit_apply", { expected_revision: s.head_revision, ops: [{ op: "add_text", id, text: words, font, size_px: 60, x: 640, y: 360, align: "center", color: "#ffffff", start: 0, duration: 4 }] });
      for (let i = 0; i < 40 && !(await text()).includes(words); i++) await wait(250); await shot("outsideadds");
      return `seen in the open window: ${(await text()).includes(words)}`;
    } finally { e.kill(); }
  },
  /** The film that is open, played from second <from> for <sec>: the stalls the app's log has from it, in the engine's words. */
  stall: async (from, sec) => {
    const f = process.env.LOCALAPPDATA + "\\dev.tomada.desktop\\logs\\tomada.log", was = fs.statSync(f).size;
    await p.locator('[role=slider][aria-label="Playhead"]').focus(); await p.keyboard.press("Home"); for (let i = 0; i < +from; i++) await p.keyboard.press("PageUp"); await blur(); await wait(2500); const a = await at();
    await p.keyboard.press("Space"); await wait(+sec * 1000); await shot("stall"); const z = await at(); if (await p.getByRole("button", { name: "Pause", exact: true }).count()) await p.keyboard.press("Space"); await wait(1500);
    const l = fs.readFileSync(f).subarray(was).toString("utf8").split("\n"), still = l.filter((x) => / no frame for /.test(x)), over = l.filter((x) => /without a frame, spent on/.test(x));
    return `${a} -> ${z}; no frame for: ${still.length}, handed over after: ${over.length}, longest line ${Math.max(0, ...l.map((x) => x.length))}, a name in them: ${/heavy|mp4|wav|Films/i.test([...still, ...over].join())}\r\n     ${still[0] ?? ""}\r\n     ${over[0] ?? ""}`;
  },
  /** Claude Code as a person would have it, with a made-up key and the made-up model of claudemodel.mjs: before `start`. */
  claude: async (project, end) => {
    const h = process.env.USERPROFILE + "\\.claude"; fs.mkdirSync(h, { recursive: true });
    fs.writeFileSync(h + "\\settings.json", JSON.stringify({ env: { ANTHROPIC_BASE_URL: "http://127.0.0.1:8766", ANTHROPIC_API_KEY: "sk-ant-made-up", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1" } }));
    spawn("C:\\in\\node.exe", ["C:\\in\\claudemodel.mjs", project, end], { detached: true, stdio: "ignore" }).unref(); await sleep(1500);
    return execSync("claude --version", { encoding: "utf8" }).trim();
  },
  /** Connects Claude Code, one turn that exports for more than a minute, and disconnects it again, so that Codex is the one after. */
  chatlong: async (folder) => {
    const set = async (name) => { await p.keyboard.press("Control+,"); await wait(700); await p.getByRole("dialog").getByText(/^(Agent|Chat)$/).first().click(); await wait(800); const b = p.getByRole("button", { name, exact: true }); if (await b.count()) await b.click(); await wait(800); const t = await text(p.getByRole("dialog").first()); await p.keyboard.press("Escape"); await wait(500); return t.slice(-200); };
    await set("Disconnect Codex"); const state = await set("Connect Claude Code"), panel = p.locator("aside[aria-label='Right panels']"), f = folder + "/exports/chat-long.mp4"; fs.mkdirSync(folder + "/exports", { recursive: true }); fs.rmSync(f, { force: true });
    await p.getByRole("tab", { name: /^(Agent|Chat)$/ }).first().click(); await wait(2500); await panel.getByRole("textbox").last().click(); await p.keyboard.type("Export the film"); await p.keyboard.press("Enter"); const t = Date.now();
    while (Date.now() - t < 150000 && !/film is exported|broke off|went wrong|try again/i.test(await text(panel))) await wait(1000);
    const s = Math.round((Date.now() - t) / 1000); await wait(1500); await shot("chatlong"); const said = (await text(panel)).slice(0, 420); await set("Disconnect Claude Code");
    return `${s} s${s < 61 ? " (TOO SHORT to prove anything)" : ""}; file: ${fs.existsSync(f) ? fs.statSync(f).size + " bytes" : "none"}; settings: ${state}; panel: ${said}`;
  },
  close: async () => {
    p.evaluate(() => window.__TAURI_INTERNALS__.invoke("plugin:window|close", { label: "main" })).catch(() => {});
    await sleep(4000);
    return ps("(Get-Process tomada* -ea 0 | Measure-Object).Count") + " Tomada programs left";
  },
};
for (const s of steps)
  try {
    const [, step, rest] = /^(\w+)=?(.*)$/s.exec(s), at1 = (rest ?? "").indexOf(","), arg = !rest ? [] : step === "stills" ? [rest.slice(0, at1), rest.slice(at1 + 1)] : rest.split(",");
    log(s, "->", (await S[step](...arg)) ?? "ok");
  } catch (e) {
    log(s, "FAILED", e.message.split("\n")[0].slice(0, 300));
    try {
      await shot("fail-" + s);
      log("   on screen:", (await text()).slice(0, 400));
    } catch {}
  }
process.exit(0);
