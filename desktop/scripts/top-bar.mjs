// The top bar in a real browser, from the narrowest window up: nothing in it lies over anything else, and a click on
// Cancel reaches Cancel. jsdom has no layout, so vitest can't see this.
// Usage: node scripts/top-bar.mjs [folder for pictures]. CHROMIUM_PATH: a Chromium, else the installed Chrome is used.
import { mkdirSync } from "node:fs";
import { chromium } from "playwright-core";
import { createServer } from "vite";

const out = process.argv[2];
if (out) mkdirSync(out, { recursive: true });
/** The narrowest the app's window gets (tauri.conf.json), where an update's words come back, and a small laptop's. */
const WIDTHS = [1100, 1241, 1366];
const NAMES = {
  short: ["Long", "Main version"],
  long: ["By the sea in winter", "Evening at the start"],
  longest: ["The long walk to the harbour at night, second cut", "Evening at the start, upright and without the interview"],
};
const running = (text) => ({ id: 901, text, undoable: false, startedAt: Date.now() - 65_000, cancellable: true, from: "p-walkthrough" });
const at = { percent: 42, stage: "drawing frames" };
const later = "Later edits won’t be included.";
const STATES = {
  saved: () => ({ toast: null }),
  "save failed": () => ({ toast: null, saveState: { kind: "failed", message: "Couldn’t save. The disk is full, so make some room and try again." } }),
  "a failed save while exporting": () => ({ ...STATES["save failed"](), exporting: true, exportProgress: at, toast: running(later) }),
  "a failed save and a refusal while exporting": () => ({ ...STATES["refused while exporting"](), saveState: STATES["save failed"]().saveState }),
  "saving while exporting": () => ({ exporting: true, exportProgress: at, saveState: { kind: "saving" }, toast: running(later) }),
  exporting: () => ({ exporting: true, exportProgress: at, toast: running(later) }),
  copying: ([name]) => ({ projectCopy: { status: "running", progress: at }, exportProgress: null, toast: running(`Copying ${name}. ${later}`) }),
  "an edit while exporting": () => ({ exporting: true, exportProgress: at, toast: { id: 902, text: "Deleted street.mov", undoable: true, projectId: "p-walkthrough" } }),
  "refused while exporting": () => ({ exporting: true, exportProgress: at, toast: { id: 903, text: "This clip can’t be longer: its file ends there.", undoable: false, detail: "source_out is past the end" } }),
  refused: () => ({ toast: { id: 904, text: "This clip can’t be longer: its file ends there.", undoable: false, detail: "source_out is past the end" } }),
  "another version": ([, version]) => ({ toast: { id: 905, text: `Claude Code is changing “${version}”, not this one.`, undoable: false, keep: true, version: "short", projectId: "p-walkthrough" } }),
};

const server = await createServer({ server: { port: 0, strictPort: false }, logLevel: "error" });
await server.listen();
const url = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch(process.env.CHROMIUM_PATH ? { executablePath: process.env.CHROMIUM_PATH } : { channel: "chrome" });
const wrong = [];
let looked = 0;
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, reducedMotion: "reduce", colorScheme: "dark" });
  page.setDefaultTimeout(30_000);
  page.on("pageerror", (e) => wrong.push(`the page: ${e.message}`));
  await page.goto(url);
  await page.getByText("First walkthrough").first().waitFor();
  const last = page.getByRole("button", { name: "Continue", exact: true });
  await ((await last.count()) ? last : page.getByText("First walkthrough").first()).click();
  await page.getByRole("button", { name: /^Version: / }).waitFor();
  await page.evaluate(async () => {
    // What only the installed app has: its window's three buttons, 44 px each, in place of the demo's badge.
    const header = document.querySelector("header");
    header.querySelector("[role=note]").style.display = "none";
    const buttons = document.createElement("div");
    buttons.style.cssText = "flex: none; width: 132px; margin-left: -2px; align-self: stretch";
    header.append(buttons);
    // The app's own state, from the context it is given in.
    const root = document.getElementById("root");
    const seen = [root[Object.keys(root).find((k) => k.startsWith("__reactContainer"))]];
    for (let f; (f = seen.pop()); ) {
      if (f.memoizedProps?.value?.getState?.().exportVideo) globalThis.film = f.memoizedProps.value;
      if (f.sibling) seen.push(f.sibling);
      if (f.child) seen.push(f.child);
    }
    globalThis.updates = (await import("/src/features/settings/updates.ts")).useUpdates;
    await document.fonts.ready;
  });
  for (const [size, names] of Object.entries(NAMES))
    for (const update of [false, true])
      for (const [state, make] of Object.entries(STATES))
        for (const width of WIDTHS) {
          await page.setViewportSize({ width, height: 900 });
          await page.evaluate(
            ([[name, version], update, state]) => {
              const { project, versions } = film.getState();
              const none = { exporting: false, exportProgress: null, projectCopy: null, saveState: { kind: "saved", at: Date.now() } };
              film.setState({ ...none, project: { ...project, name }, versions: versions.map((v) => (v.name === "main" ? { ...v, title: version } : v)), ...state });
              // Waits, for a film is being exported or not: the longest it says.
              updates.setState({ later: null, step: update ? { version: "9.9.9", at: "ready" } : null });
            },
            [names, update, make(names)],
          );
          await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
          const found = await page.evaluate(
            ([exporting, update, capped]) => {
              const header = document.querySelector("header");
              const box = (e) => e.getBoundingClientRect();
              const said = (e) => (e.getAttribute("aria-label") ?? e.textContent).trim().slice(0, 40);
              const faults = [];
              // A click at both ends and in the middle of each button reaches it. "Later" of an update is one of them.
              for (const b of header.querySelectorAll("button")) {
                const r = box(b);
                // In the fullest bar "Edit | Review" has only the one of the other side.
                if (!r.width && b.closest("[role=group]")) continue;
                for (const x of [r.left + 4, (r.left + r.right) / 2, r.right - 4]) {
                  const hit = document.elementFromPoint(x, (r.top + r.bottom) / 2);
                  if (!b.contains(hit)) { faults.push(`a click on “${said(b)}” meets ${hit ? `“${said(hit.closest("button") ?? hit)}”` : "nothing"}`); break; }
                }
              }
              // What the bar holds stands side by side, inside the window.
              const parts = [...header.children].filter((e) => box(e).width > 0 && getComputedStyle(e).position !== "absolute" && !e.matches(".visually-hidden"));
              parts.forEach((e, i) => { const next = parts[i + 1]; if (next && box(e).right > box(next).left + 1) faults.push(`“${said(e)}” lies over “${said(next)}” by ${Math.round(box(e).right - box(next).left)} px`); });
              if (box(parts.at(-1)).right > innerWidth + 9) faults.push(`the bar is ${Math.round(box(parts.at(-1)).right - innerWidth)} px too wide`);
              // Nor do the words in them, as far as they are shown: a box can be narrower than what it holds.
              for (const e of header.querySelectorAll("span, svg")) {
                if (e.closest(".visually-hidden") || (e.localName === "span" && ![...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim()))) continue;
                let { left, right, top, bottom } = box(e);
                for (let a = e.parentElement; a !== header; a = a.parentElement) if (getComputedStyle(a).overflowX !== "visible") { const c = box(a); left = Math.max(left, c.left); right = Math.min(right, c.right); top = Math.max(top, c.top); bottom = Math.min(bottom, c.bottom); }
                if (right - left < 2 || bottom - top < 2) continue;
                const mine = parts.find((p) => p.contains(e));
                for (const x of [left + 1, (left + right) / 2, right - 1]) {
                  const hit = document.elementFromPoint(x, (top + bottom) / 2);
                  const other = parts.find((p) => p !== mine && p.contains(hit));
                  if (mine && other) { faults.push(`“${said(e) || said(mine)}” and “${said(other)}” lie over each other`); break; }
                }
                if (mine && right > box(mine).right + 1) faults.push(`“${said(e)}” stands out of its place`);
              }
              const status = header.querySelector("[data-testid=action-status]");
              if (exporting) {
                const whole = [...status.querySelectorAll("button, [class*=percent], [class*=elapsed]")];
                if (!whole.some((e) => /^Cancel/.test(e.textContent)) || !whole.some((e) => /42%/.test(e.textContent))) faults.push("no Cancel or no percent");
                for (const e of whole) if (e.scrollWidth > e.clientWidth + 1 && e.clientWidth || box(e).right > box(status).right + 1) faults.push(`“${said(e)}” is cut off`);
              }
              // The sentence and "Saved" go before a name is cut.
              const cut = capped ? [] : [...header.querySelectorAll("[class*=_name_]")].filter((e) => e.scrollWidth > e.clientWidth);
              const gone = (e) => !e || box(e).top >= box(e.parentElement).bottom;
              if (header.querySelectorAll("[class*=_name_]").length !== 2) faults.push("the names aren’t found");
              if (cut.length && !gone(header.querySelector("[data-working]"))) faults.push("a name is cut while the sentence is there");
              if (cut.length && !gone(header.querySelector("[data-whole] > *"))) faults.push("a name is cut while Saved is there");
              if (update && !/Update waits|Restart to update/.test(header.textContent)) faults.push("no update in the bar");
              return faults;
            },
            // The longest names are cut at their own most, however much room there is.
            [/ing/.test(state), update, size === "longest"],
          );
          looked++;
          const name = `${width} ${state}, ${size} names${update ? ", an update" : ""}`;
          for (const f of found) wrong.push(`${name}: ${f}`);
          if (out) await page.locator("header").first().screenshot({ path: `${out}/${name.replace(/[ ,]+/g, "-")}.png` });
        }
} finally {
  await browser.close();
  await server.close();
}
if (looked !== WIDTHS.length * 6 * Object.keys(STATES).length) wrong.push(`only ${looked} looked at`);
for (const w of wrong) console.log(`WRONG ${w}`);
console.log(wrong.length ? `${wrong.length} wrong in ${looked} states of the top bar` : `The top bar holds in all ${looked} states.`);
process.exit(wrong.length ? 1 : 0);
