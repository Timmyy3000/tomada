// pictures.mjs <out> <seconds per scene, JSON> [stills]: draws the scenes in Chrome, 30 pictures a second, and makes a film of each without sound.
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import fs from "node:fs";
const [out, lengths, stills] = process.argv.slice(2), HERE = new URL(".", import.meta.url).pathname;
const b = await chromium.launch({ channel: "chrome", args: ["--disable-gpu"] });
const make = async ([name, seconds]) => {
  const p = await b.newPage({ viewport: { width: 1920, height: 1080 } });
  await p.setContent(`<style>*{margin:0}</style><svg id="s" width="1920" height="1080" viewBox="0 0 1920 1080" xmlns="http://www.w3.org/2000/svg"></svg><script>${fs.readFileSync(HERE + "scenes.js", "utf8")}</script>`);
  if (stills) { for (const t of [0, seconds / 2]) { await p.evaluate(([n, t]) => draw(n, t), [name, t]); await p.screenshot({ path: `${out}/${name}-${t ? "b" : "a"}.png` }); } return; }
  const ff = spawn("ffmpeg", ["-v", "error", "-y", "-f", "image2pipe", "-c:v", "mjpeg", "-r", "30", "-i", "-", "-vf", "scale=out_color_matrix=bt709:out_range=tv", "-c:v", "libx264", "-preset", "slow", "-tune", "animation", "-crf", "21", "-g", "30", "-pix_fmt", "yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv", `${out}/${name}-silent.mp4`], { stdio: ["pipe", "inherit", "inherit"] });
  for (let i = 0; i < Math.round(seconds * 30); i++) { await p.evaluate(([n, t]) => draw(n, t), [name, i / 30]); if (!ff.stdin.write(await p.screenshot({ type: "jpeg", quality: 97 }))) await new Promise((r) => ff.stdin.once("drain", r)); }
  ff.stdin.end(); await new Promise((ok, no) => ff.on("close", (c) => (c ? no(new Error("ffmpeg " + c)) : ok()))); console.log(name, seconds, "s", fs.statSync(`${out}/${name}-silent.mp4`).size, "bytes");
};
await Promise.all(Object.entries(JSON.parse(lengths)).map(make)); await b.close();
