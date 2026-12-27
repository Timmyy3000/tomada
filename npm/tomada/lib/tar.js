import { spawn } from "node:child_process";
import { closeSync, mkdirSync, openSync, writeSync } from "node:fs";
import { dirname } from "node:path";
import { onPath, outside } from "./system.js";

const BLOCK = 512;
/** Entries in one archive, wanted or not. */
const ENTRIES = 10000;

/**
 * Take single files out of a .tar.xz whose hash was checked: `wanted` maps their whole names inside to where they go.
 * Nothing else is written, and no name, link or right in the archive decides where: it can only have a file or not.
 * `most`: bytes it may be unpacked, all of it counted. Node has no xz, so the system's is used.
 */
export async function untar(file, wanted, most) {
  const xz = onPath("xz");
  if (!xz) throw new Error("this needs the program xz");
  const unpacker = spawn(xz, ["--decompress", "--stdout", "--quiet", "--memlimit-decompress=256MiB", "--", file], { cwd: dirname(xz), env: outside(), stdio: ["ignore", "pipe", "pipe"] });
  let said = "";
  unpacker.stderr.on("data", (part) => (said = (said + part).slice(0, 500)));
  const ended = new Promise((go) => {
    unpacker.on("error", (e) => go(e.message));
    unpacker.on("close", (code) => go(code === 0 ? null : said.trim() || `xz ended with ${code}`));
  });
  const reader = new Reader(wanted);
  let all = 0;
  try {
    for await (const part of unpacker.stdout) {
      all += part.length;
      if (all > most) throw new Error("the archive is larger than it should be");
      reader.take(part);
    }
    const wrong = await ended;
    if (wrong) throw new Error(`the archive can't be unpacked: ${wrong}`);
    reader.end();
  } finally {
    unpacker.kill();
    reader.close();
  }
}

/** A tar archive, as it comes. */
class Reader {
  constructor(wanted) {
    this.left = new Map(Object.entries(wanted));
    this.head = Buffer.alloc(BLOCK);
    this.filled = 0;
    this.entries = 0;
    /** Bytes of the entry still to come, those that fill its last block, and the file they go to, if to any. */
    [this.rest, this.fill, this.to] = [0, 0, null];
    /** The entry before this one says something of it, such as a longer name: then its own is not its name. */
    this.told = false;
    this.over = false;
  }

  take(part) {
    let at = 0;
    while (at < part.length && !this.over) {
      if (this.rest > 0) {
        const n = Math.min(this.rest, part.length - at);
        if (this.to !== null) for (let done = 0; done < n; ) done += writeSync(this.to, part, at + done, n - done);
        this.rest -= n;
        at += n;
        if (this.rest === 0) this.close();
      } else if (this.fill > 0) {
        const n = Math.min(this.fill, part.length - at);
        this.fill -= n;
        at += n;
      } else {
        const n = Math.min(BLOCK - this.filled, part.length - at);
        part.copy(this.head, this.filled, at, at + n);
        this.filled += n;
        at += n;
        if (this.filled === BLOCK) this.entry();
      }
    }
  }

  entry() {
    this.filled = 0;
    const head = this.head;
    // Two empty blocks end it, and one is enough to know.
    if (head.every((b) => b === 0)) return void (this.over = true);
    const text = (from, to) => head.toString("latin1", from, to).split("\0")[0];
    const number = (from, to) => {
      const digits = text(from, to).trim();
      if (!/^[0-7]{1,12}$/.test(digits)) throw new Error("the archive's list can't be read");
      return parseInt(digits, 8);
    };
    const sum = head.reduce((sum, b, i) => sum + (i >= 148 && i < 156 ? 32 : b), 0);
    if (sum !== number(148, 156)) throw new Error("the archive's list can't be read");
    if (++this.entries > ENTRIES) throw new Error("the archive has too many files");
    const kind = String.fromCharCode(head[156]);
    const size = number(124, 136);
    const plain = kind === "0" || kind === "\0";
    this.rest = size;
    this.fill = (BLOCK - (size % BLOCK)) % BLOCK;
    const prefix = head.toString("latin1", 257, 263) === "ustar\0" ? text(345, 500) : "";
    const name = (prefix ? `${prefix}/` : "") + text(0, 100);
    const told = this.told;
    this.told = "LKxg".includes(kind);
    const goes = told ? undefined : this.left.get(name);
    if (goes === undefined) return;
    if (!plain) throw new Error(`${name} in the archive is no plain file`);
    this.left.delete(name);
    mkdirSync(dirname(goes), { recursive: true });
    // Only where nothing is yet.
    this.to = openSync(goes, "wx", 0o755);
    if (size === 0) this.close();
  }

  close() {
    if (this.to !== null) closeSync(this.to);
    this.to = null;
  }

  end() {
    if (this.left.size) throw new Error(`the archive has no ${[...this.left.keys()].join(" or ")}`);
    if (this.rest > 0 || !this.over) throw new Error("the archive ends too early");
  }
}
