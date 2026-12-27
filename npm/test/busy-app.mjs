// `npx tomada app` starts the installer it just downloaded. A program holding the fresh file — a virus scanner, most
// often — can make that start fail for a moment (EBUSY, EACCES or EPERM). startInstaller waits only that out, keeps to
// the file that was checked, starts it again only after a look that could read it, and else says in plain words that
// the file is held and can be started by hand. inWork keeps that file on disk when it is held to the end, and never
// lets a failed clean-up hide the first error.
//
//   node npm/test/busy-app.mjs
//
// The waiting, the look and the folder's keeping run everywhere, with stand-ins. On Windows the file is really held
// open with no sharing, so the start fails as it would for a scanner, and we see it waited and then went through.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { inWork, startInstaller } from "../tomada/lib/app.js";

const hashOf = (path) => createHash("sha256").update(readFileSync(path)).digest("hex");
const busy = (code) => ({ error: Object.assign(new Error(code), { code }) });
const work = mkdtempSync(join(tmpdir(), "tomada-busy-"));
const noNap = () => {};

try {
  // A stand-in for the downloaded installer. Its bytes are what the hash guards; the fake `spawn` never runs it.
  const file = join(work, "setup.exe");
  writeFileSync(file, "installer v1");
  const sha = hashOf(file);

  // Held for a few starts, then free: it is tried again until it goes through.
  {
    let tries = 0;
    const tryStart = () => (++tries < 3 ? busy("EBUSY") : { error: null, status: 0, stdout: "ok" });
    assert.equal(startInstaller(file, ["/S"], sha, tryStart, noNap), "ok");
    assert.equal(tries, 3, "it kept trying until the file was free");
  }

  // Each held code is waited out; nothing else is.
  for (const code of ["EBUSY", "EACCES", "EPERM"]) {
    let tries = 0;
    const tryStart = () => (++tries < 2 ? busy(code) : { error: null, status: 0, stdout: "" });
    startInstaller(file, [], sha, tryStart, noNap);
    assert.equal(tries, 2, `${code} is waited out`);
  }
  {
    let tries = 0;
    const tryStart = () => ((tries += 1), busy("ENOENT"));
    assert.throws(() => startInstaller(file, [], sha, tryStart, noNap), /couldn't start/);
    assert.equal(tries, 1, "a start error that isn't a held file is not waited out");
  }

  // An installer that runs but ends with an error is a plain failure, not something to wait out.
  {
    let tries = 0;
    const tryStart = () => ((tries += 1), { error: null, status: 1, stderr: "it broke" });
    assert.throws(() => startInstaller(file, [], sha, tryStart, noNap), /ended with an error/);
    assert.equal(tries, 1);
  }

  // If the file is changed while it is held, it is not started: only the file that was checked may run.
  {
    let tries = 0;
    const tryStart = () => ((tries += 1), busy("EBUSY"));
    const tamper = () => writeFileSync(file, "installer v2 — a different file");
    assert.throws(() => startInstaller(file, ["/S"], sha, tryStart, tamper), /was changed/);
    assert.equal(tries, 1, "it stops the moment the change is seen, before starting it");
    writeFileSync(file, "installer v1");
    assert.equal(hashOf(file), sha);
  }

  // A file that can't be read at the look counts as still held: it is not started until a look has succeeded.
  {
    const comes = join(work, "comesback.exe");
    writeFileSync(comes, "installer v1");
    const csha = hashOf(comes);
    rmSync(comes); // gone, so a look can't read it
    let tries = 0;
    let startedWhileGone = false;
    const tryStart = () => {
      tries += 1;
      if (tries > 1 && !existsSync(comes)) startedWhileGone = true; // the bug: a start with no good look behind it
      return existsSync(comes) ? { error: null, status: 0, stdout: "started" } : busy("EBUSY");
    };
    let naps = 0;
    const sleep = () => void (++naps === 3 && writeFileSync(comes, "installer v1")); // comes back on the third wait
    assert.equal(startInstaller(comes, ["/S"], csha, tryStart, sleep), "started");
    assert.ok(!startedWhileGone, "it must not start the file while a look can't read it");
    assert.ok(naps >= 3, "it waited through the looks that couldn't read the file");
  }

  // Held the whole time: it gives up with words about the file, where it lies, and starting it by hand — and marks it held.
  {
    const tryStart = () => busy("EBUSY");
    assert.throws(
      () => startInstaller(file, ["/S"], sha, tryStart, noNap),
      (e) => e.held === true && e.message.includes(file) && /holding/.test(e.message) && /yourself/.test(e.message),
    );
  }

  // inWork keeps the folder when the installer is held to the end, so the file it named can be started by hand.
  {
    let dir;
    await assert.rejects(
      inWork(async (at) => {
        dir = at;
        writeFileSync(join(at, "setup.exe"), "x");
        throw Object.assign(new Error("held to the end"), { held: true });
      }),
      (e) => e.held === true && /held/.test(e.message),
    );
    assert.ok(existsSync(dir) && existsSync(join(dir, "setup.exe")), "a held installer's folder is kept");
    rmSync(dir, { recursive: true, force: true });
  }

  // A normal failure removes the folder, and the first error is not hidden by the clean-up.
  {
    let dir;
    await assert.rejects(
      inWork(async (at) => {
        dir = at;
        throw new Error("boom");
      }),
      /boom/,
    );
    assert.ok(!existsSync(dir), "the folder is removed on a normal failure");
  }

  // A clean-up that itself throws never replaces the real error, and never spoils a result.
  {
    await assert.rejects(
      inWork(
        async () => {
          throw new Error("first");
        },
        () => {
          throw new Error("clean-up blew up");
        },
      ),
      /first/,
    );
    const ok = await inWork(
      async () => 7,
      () => {
        throw new Error("clean-up blew up");
      },
    );
    assert.equal(ok, 7);
  }

  // On Windows, really hold the file open with no sharing, as a scanner would, and watch it wait then start.
  if (process.platform === "win32") {
    const exe = join(work, "mini.exe");
    // whoami.exe with no arguments prints a line and exits 0 — a harmless stand-in that can really be started.
    copyFileSync(join(process.env.SystemRoot ?? "C:\\Windows", "System32", "whoami.exe"), exe);
    const esha = hashOf(exe);
    const ready = join(work, "held");
    rmSync(ready, { force: true });
    // A helper holds the file open for read with FileShare.None for a few seconds; nothing else can start it meanwhile.
    const script = `$f=[System.IO.File]::Open('${exe}',[System.IO.FileMode]::Open,[System.IO.FileAccess]::Read,[System.IO.FileShare]::None); New-Item -ItemType File -Path '${ready}' -Force | Out-Null; Start-Sleep -Milliseconds 3000; $f.Close()`;
    const holder = spawn("powershell", ["-NoProfile", "-NonInteractive", "-Command", script], { stdio: "ignore" });
    holder.unref();
    for (let waited = 0; !existsSync(ready); waited += 50) {
      assert.ok(waited < 15_000, "the helper never took hold of the file");
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 50);
    }
    const began = Date.now();
    const out = startInstaller(exe, [], esha); // real spawn, real waiting
    const took = Date.now() - began;
    assert.equal(typeof out, "string", "the file started once it was free");
    assert.ok(took >= 150, `it should have waited out the held file, waited ${took} ms`);
    spawnSync("taskkill", ["/PID", String(holder.pid), "/T", "/F"], { stdio: "ignore" });
    console.log(`Windows: a file held with no sharing was waited out for ${took} ms, then started.`);
  }

  console.log("busy-app: ok");
} finally {
  rmSync(work, { recursive: true, force: true });
}
