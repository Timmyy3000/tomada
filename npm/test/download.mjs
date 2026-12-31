#!/usr/bin/env node
/** A download that can't be written ends with an error its caller can catch: node npm/test/download.mjs */
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs, { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { download } from "../tomada/lib/system.js";

const body = Buffer.alloc(3_000_000, 7);
const wanted = { sha256: createHash("sha256").update(body).digest("hex"), bytes: body.length };
const server = createServer((_, answer) => answer.end(body)).listen(0, "127.0.0.1");
await new Promise((go) => server.once("listening", go));
const url = `http://127.0.0.1:${server.address().port}/`;
const dir = mkdtempSync(join(tmpdir(), "tomada-download-"));
const write = fs.write;
try {
  const good = join(dir, "good");
  await download(url, good, wanted);
  assert.ok(readFileSync(good).equals(body));

  await assert.rejects(download(url, join(dir, "none", "file"), wanted), { code: "ENOENT" });

  const there = join(dir, "there");
  writeFileSync(there, "another's");
  await assert.rejects(download(url, there, wanted), { code: "EEXIST" });
  assert.equal(readFileSync(there, "utf8"), "another's");

  // The disk is full from the third write on.
  let writes = 0;
  fs.write = (...args) => (++writes < 3 ? write(...args) : args.at(-1)(Object.assign(new Error("no space left"), { code: "ENOSPC" })));
  const full = join(dir, "full");
  await assert.rejects(download(url, full, wanted), { code: "ENOSPC" });
  assert.ok(writes >= 3 && !existsSync(full), "nothing of it stays");
  console.log("ok");
} finally {
  fs.write = write;
  server.close();
  server.closeAllConnections();
  rmSync(dir, { recursive: true, force: true });
}
