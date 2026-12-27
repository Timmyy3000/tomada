#!/usr/bin/env node
/**
 * Archives made to do harm, given to what unpacks FFmpeg for Linux: nothing is written but the files that were asked
 * for, to the places they were asked to, and what is wrong is refused. Needs xz.
 *
 *   node npm/test/archives.mjs
 */
import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { untar } from "../tomada/lib/tar.js";

const home = mkdtempSync(join(realpathSync(tmpdir()), "tomada archives "));
let failed = 0;
const check = (what, ok, detail = "") => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${ok ? "" : `: ${detail}`}`);
  if (!ok) failed++;
};

/** One entry. `more` changes the header before its sum is made, or with `sum` the sum itself. */
function entry(name, data = "", { kind = "0", link = "", size, sum, mode = "0000755", prefix = "" } = {}) {
  const body = Buffer.from(data);
  const head = Buffer.alloc(512);
  const octal = (n) => n.toString(8).padStart(11, "0");
  head.write(name, 0, 100, "latin1");
  head.write(mode, 100);
  head.write("0000000", 108);
  head.write("0000000", 116);
  if (Buffer.isBuffer(size)) size.copy(head, 124);
  else head.write(size ?? octal(body.length), 124);
  head.write(octal(0), 136);
  head.write(kind, 156, "latin1");
  head.write(link, 157, 100, "latin1");
  head.write("ustar\0" + "00", 257, "latin1");
  head.write(prefix, 345, "latin1");
  head.fill(32, 148, 156);
  head.write((sum ?? head.reduce((a, b) => a + b, 0)).toString(8).padStart(6, "0") + "\0 ", 148);
  return Buffer.concat([head, body, Buffer.alloc((512 - (body.length % 512)) % 512)]);
}
const END = Buffer.alloc(1024);
const pack = (tar) => {
  const made = spawnSync("xz", ["-c", "-0"], { input: tar, maxBuffer: 1 << 30 });
  if (made.status !== 0) throw new Error(`xz: ${made.stderr}`);
  return made.stdout;
};
const all = (dir) => readdirSync(dir, { withFileTypes: true, recursive: true }).filter((e) => !e.isDirectory()).map((e) => join(e.parentPath ?? e.path, e.name).slice(dir.length + 1)).sort();

const good = entry("x/bin/tool", "the tool");
let nth = 0;
/** Unpack `parts` in a folder of its own. What was said, and every file that is there afterwards but the archive. */
async function attempt(parts, { most = 1 << 20, raw, before } = {}) {
  const dir = join(home, `${++nth}`);
  mkdirSync(join(dir, "in"), { recursive: true });
  const file = join(dir, "archive");
  writeFileSync(file, raw ?? pack(Buffer.concat(parts)));
  before?.(dir);
  const said = await untar(file, { "x/bin/tool": join(dir, "in", "bin", "tool"), "x/lib/lib.so.1.2": join(dir, "in", "lib", "lib.so.1") }, most).then(() => null, (e) => e.message);
  return { said, dir, files: all(dir).filter((f) => f !== "archive") };
}
const whole = [good, entry("x/lib/lib.so.1.2", "a library")];
const both = ["in/bin/tool", "in/lib/lib.so.1"];
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

try {
  let r = await attempt([...whole, END]);
  check("a good one", r.said === null && same(r.files, both) && readFileSync(join(r.dir, "in/bin/tool"), "utf8") === "the tool", r.said);

  // What is not asked for is passed by, wherever it wants to go.
  const evil = join(home, "evil");
  const strangers = [
    entry("../evil", "x"), entry("../../evil", "x"), entry(evil, "x"), entry("x/bin/../../../evil", "x"), entry("in/bin/tool", "x"),
    entry("x/lib", "", { kind: "2", link: home }), entry("x/bin", "", { kind: "2", link: "/tmp" }), entry("x/way", "", { kind: "1", link: "/etc/passwd" }),
    entry("x/pipe", "", { kind: "6" }), entry("x/disk", "", { kind: "3" }), entry("evil", "x", { prefix: home }),
  ];
  r = await attempt([...strangers, ...whole, ...strangers, END]);
  check("paths that lead out, links and devices leave nothing", r.said === null && same(r.files, both) && !existsSync(evil) && !lstatSync(join(r.dir, "in/lib")).isSymbolicLink(), `${r.said} ${r.files}`);

  // One that was asked for has to be a plain file.
  for (const [what, kind] of [["a link", "2"], ["a hard link", "1"], ["a pipe", "6"], ["a folder", "5"]]) {
    r = await attempt([entry("x/bin/tool", "", { kind, link: "/bin/sh" }), whole[1], END]);
    check(`${what} in the place of a program`, /no plain file/.test(r.said) && !r.files.includes("in/bin/tool"), r.said);
  }

  // A name given beside the entry is its real one: neither it nor the short one is then taken.
  for (const [what, kind, data] of [["a longer name", "L", "../../evil\0"], ["a name of another kind", "x", "22 path=../../../evil\n"], ["a link's longer name", "K", "/etc/passwd\0"]]) {
    r = await attempt([entry("././@LongLink", data, { kind }), good, whole[1], END]);
    check(`${what} before a program`, /has no x\/bin\/tool/.test(r.said) && !r.files.includes("in/bin/tool") && !existsSync(evil), `${r.said} ${r.files}`);
  }

  r = await attempt([good, entry("x/bin/tool", "another"), whole[1], END]);
  check("the same name twice: the first counts", r.said === null && readFileSync(join(r.dir, "in/bin/tool"), "utf8") === "the tool", r.said);

  // Larger than it may be: stopped on the way, whether the large part was asked for or not.
  const zeros = Buffer.alloc(64 << 20);
  for (const name of ["x/bin/tool", "x/other"]) {
    r = await attempt([entry(name, zeros), whole[1], END]);
    const kept = existsSync(join(r.dir, "in/bin/tool")) ? lstatSync(join(r.dir, "in/bin/tool")).size : 0;
    check(`64 MB where 1 are allowed, as ${name}`, /larger than it should be/.test(r.said) && kept <= 1 << 20, `${r.said} ${kept}`);
  }
  r = await attempt([...Array.from({ length: 10001 }, () => entry("x/a")), ...whole, END], { most: 16 << 20 });
  check("too many files", /too many files/.test(r.said), r.said);

  // Sizes and lists that aren't right.
  const wrong = { "a size past the end": { size: "77777777777" }, "a size below zero": { size: "-0000000001" }, "a size in another form": { size: Buffer.from([0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8]) }, "no size": { size: "\0" }, "a wrong sum": { sum: 1234 } };
  for (const [what, how] of Object.entries(wrong)) {
    r = await attempt([entry("x/bin/tool", "the tool", how), whole[1], END]);
    check(what, r.said !== null, `${r.said} ${r.files}`);
  }
  const tar = Buffer.concat([...whole, END]);
  for (const [what, options] of Object.entries({
    "one that ends in a file": { raw: pack(tar.subarray(0, 515)) },
    "one without its end": { raw: pack(tar.subarray(0, tar.length - 1024)) },
    "one cut off as packed": { raw: pack(tar).subarray(0, 60) },
    "no archive at all": { raw: Buffer.from("not one") },
    "an empty file": { raw: Buffer.alloc(0) },
    "one that lacks a file": { raw: pack(Buffer.concat([good, END])) },
  })) {
    r = await attempt([], options);
    check(what, r.said !== null, `${r.files}`);
  }

  // What is there already is not written over or through.
  r = await attempt([...whole, END], {
    before(dir) {
      mkdirSync(join(dir, "in/bin"));
      symlinkSync(evil, join(dir, "in/bin/tool"));
    },
  });
  check("a link that lies where a program goes", r.said !== null && !existsSync(evil), r.said);
} finally {
  rmSync(home, { recursive: true, force: true });
}
console.log(failed ? `${failed} failed` : "all well");
process.exit(failed ? 1 : 0);
