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
  await invoke("panel");
  const name = (await invoke("awake")) ? "asked to stay awake" : "as usual";
  // Frames from shared memory, in a canvas of each window: this page draws both.
  const got = new Promise((r) => { window.chrome?.webview?.addEventListener?.("sharedbufferreceived", (e) => r(e.getBuffer()), { once: true }); setTimeout(() => r(null), 5000); });
  const memory = (await invoke("share")) ? await got : null;
  await say("shared memory", memory ? memory.byteLength : null);
  const mine = document.body.appendChild(document.createElement("canvas"));
  const drawIn = (c) => {
    [c.width, c.height] = [960, 540];
    const gl = c.getContext("webgl2", { preserveDrawingBuffer: true, antialias: false });
    const t = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.framebufferTexture2D((gl.bindFramebuffer(gl.READ_FRAMEBUFFER, gl.createFramebuffer()), gl.READ_FRAMEBUFFER), gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0);
    return () => {
      gl.bindFramebuffer(gl.READ_FRAMEBUFFER, null); gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, null);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, 960, 540, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(memory, 64, 960 * 540 * 4));
      const f = gl.createFramebuffer(); gl.bindFramebuffer(gl.READ_FRAMEBUFFER, f);
      gl.framebufferTexture2D(gl.READ_FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0);
      gl.blitFramebuffer(0, 0, 960, 540, 0, 0, 960, 540, gl.COLOR_BUFFER_BIT, gl.NEAREST);
      gl.deleteFramebuffer(f);
      const p = new Uint8Array(4); gl.bindFramebuffer(gl.READ_FRAMEBUFFER, null); gl.readPixels(5, 5, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, p);
      return p[0];
    };
  };
  const frames = async (what) => {
    if (!memory) return;
    const a = drawIn(mine);
    const copy = canvas.ownerDocument.body.appendChild(canvas.ownerDocument.createElement("canvas"));
    [copy.width, copy.height] = [960, 540];
    const g = copy.getContext("2d", { alpha: false });
    // As the app does it: the editor's canvas, just drawn, copied into the small window's.
    const b = () => (g.drawImage(mine, 0, 0), g.getImageData(5, 5, 1, 1).data[0]);
    const seen = [new Set(), new Set()];
    let on = true, took = 0, n = 0;
    const each = () => { if (!on) return; const t = performance.now(); seen[0].add(a()); seen[1].add(b()); took += performance.now() - t; n++; small.requestAnimationFrame(each); };
    small.requestAnimationFrame(each);
    await new Promise((r) => small.setTimeout(r, 2000));
    on = false;
    await say(`${name}, live frames, ${what}`, { editorsCanvas: seen[0].size, smallCanvas: seen[1].size, of: n, msForBoth: +(took / n).toFixed(1) });
  };
  await frames("both shown");
  await sleep(1500);
  await invoke("memory", { when: "both" });
  await rates("both shown", small);
  await invoke("editor", { show: false, page: false });
  await sleep(1000);
  await rates("editor's window hidden", small);
  await invoke("editor", { show: false, page: true });
  await sleep(1000);
  await rates(`${name}, editor's window and page hidden`, small);
  await frames("editor hidden");
  await invoke("stop_drawing");
  await new Promise((r) => small.setTimeout(r, 1000));
  const before = await invoke("cpu");
  await new Promise((r) => small.setTimeout(r, 15000));
  await say(`${name}, processor seconds in 15 s, editor hidden and nothing going on`, +((await invoke("cpu")) - before).toFixed(2));
  await invoke("memory", { when: "small alone" });
  await invoke("over");
  await rates(`${name}, another program full screen`, small);
  await invoke("editor", { show: true, page: true });
  await sleep(1000);
  await rates("editor back", small);
  await invoke("done");
})().catch(async (e) => { await say("FAILED", String(e && e.stack || e)); await invoke("done"); });
