// github.mjs <folder>: stands in for github.com and api.github.com on this machine alone: a list of releases with one more, and that one's files.
import https from "node:https";
import fs from "node:fs";
import path from "node:path";
const D = process.argv[2], log = (...a) => fs.appendFileSync(path.join(D, "server.txt"), a.join(" ") + "\n");
https.createServer({ pfx: fs.readFileSync(path.join(D, "cert.pfx")), passphrase: "trial" }, (q, r) => {
  const host = q.headers.host, name = path.posix.basename(new URL(q.url, "https://x").pathname);
  const is = host === "api.github.com" && /\/releases\b/.test(q.url) ? "releases.json" : host === "github.com" && q.url.startsWith(`/Timmyy3000/tomada/releases/download/v${process.argv[3]}/`) ? name : "";
  const f = is && path.join(D, "files", is), there = f && fs.existsSync(f);
  log(new Date().toISOString().slice(11, 23), q.method, host + q.url, there ? fs.statSync(f).size : 404);
  if (!there) return r.writeHead(404).end();
  r.writeHead(200, { "content-type": /json$/.test(is) ? "application/json" : "application/octet-stream", "content-length": fs.statSync(f).size, "access-control-allow-origin": "*" });
  fs.createReadStream(f).pipe(r);
}).listen(443, "127.0.0.1", () => log("listening"));
