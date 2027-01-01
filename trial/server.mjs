// server.mjs <folder with new, old and their signatures> <port>: a release on this computer alone, for test builds. mode.txt beside it says how it behaves.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
const [D, port = "8766"] = process.argv.slice(2), f = (n) => path.join(D, n), mode = () => fs.readFileSync(f("mode.txt"), "utf8").trim();
const log = (...a) => fs.appendFileSync(f("server.txt"), a.join(" ") + "\n"), S = JSON.parse(fs.readFileSync(f("server.json"), "utf8"));
const good = fs.readFileSync(f("new")), bad = Buffer.from(good);
bad[bad.length >> 1] ^= 1;
http.createServer((q, r) => {
  const m = mode();
  log(new Date().toISOString().slice(11, 23), m, q.method, q.url);
  if (q.url === "/releases") return r.writeHead(200, { "content-type": "application/json", "access-control-allow-origin": "*" }).end(fs.readFileSync(f("releases.json")));
  if (q.url === "/latest.json") {
    if (m === "none") return r.writeHead(404).end();
    // "older": the older file's own good signature, announced as the new version.
    const signature = fs.readFileSync(f(m === "older" ? "old.sig" : m === "stranger" ? "stranger.sig" : "new.sig"), "utf8").trim();
    return r.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ version: S.version, platforms: { [S.platform]: { url: `http://127.0.0.1:${port}/file`, signature } } }));
  }
  const body = m === "older" ? fs.readFileSync(f("old")) : m === "changed" ? bad : good;
  r.writeHead(200, { "content-type": "application/octet-stream", "content-length": body.length });
  let at = 0;
  const step = m === "slow" ? 400_000 : 4_000_000;
  const next = () => {
    if (r.destroyed) return log("   the app hung up at", at);
    if (m === "cut" && at > body.length / 3) return log("   cut at", at), r.destroy();
    if (at >= body.length) return r.end();
    r.write(body.subarray(at, (at += step)));
    setTimeout(next, m === "slow" ? 60 : 2);
  };
  next();
}).listen(Number(port), "127.0.0.1", () => log("listening"));
