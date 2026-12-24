// One page, two windows: this page opens the small window and draws in it. Every fact is printed by the native side.
const { invoke } = window.__TAURI__.core;
const say = (what, v) => invoke("say", { what, value: JSON.stringify(v) });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rates(name, small) {
  const c = { mainFrames: 0, smallFrames: 0, timers: 0, messages: 0 };
  let on = true;
  const loop = (w, k) => { const f = () => { if (on) { c[k]++; w.requestAnimationFrame(f); } }; w.requestAnimationFrame(f); };
  loop(window, "mainFrames");
  loop(small, "smallFrames");
  const t = setInterval(() => c.timers++, 50);
  await new Promise((r) => small.setTimeout(r, 3000));
  on = false;
  clearInterval(t);
  await say(name, { ...c, main: document.visibilityState, small: small.document.visibilityState });
}
(async () => {
  await sleep(1500);
  await invoke("memory", { when: "editor alone" });
  const small = window.open("float.html", "float", "width=480,height=270");
  await say("opened", !!small);
  for (let i = 0; i < 100 && !(small.document?.title === "float" && small.document.readyState === "complete"); i++) await sleep(100);
  const root = small.document.getElementById("root");
  await say("reaches its document", !!root);
  const canvas = root.ownerDocument.createElement("canvas");
  root.append(canvas);
  await say("webgl there", !!canvas.getContext("webgl2"));
  await say("small window has native calls", typeof small.__TAURI_INTERNALS__);
  await invoke("place");
  await sleep(1500);
  await invoke("memory", { when: "both" });
  await rates("both shown", small);
  await invoke("editor", { show: false, page: false });
  await sleep(1000);
  await rates("editor's window hidden", small);
  await invoke("editor", { show: false, page: true });
  await sleep(1000);
  await rates("editor's window and page hidden", small);
  await invoke("memory", { when: "small alone" });
  await invoke("over");
  await rates("while another program is full screen", small);
  await invoke("editor", { show: true, page: true });
  await sleep(1000);
  await rates("editor back", small);
  await invoke("done");
})().catch(async (e) => { await say("FAILED", String(e && e.stack || e)); await invoke("done"); });
