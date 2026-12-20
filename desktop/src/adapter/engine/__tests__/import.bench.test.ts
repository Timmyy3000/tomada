import { clear, entries } from "../../../app/perf";
import { ImportQueue, LIMITS, type ImportEvent, type ImportOne } from "../../importQueue";
import { EngineClient } from "../engineClient";
import { env, nodeModule, spawnEngine, type NodeTransport } from "./nodeTransport";

/*
 * Import timing against the real engine, through the same queue the app uses.
 * Not a regular test: it runs only when both are set, for example
 *   TOMADA_MCP=/path/to/tomada-mcp TOMADA_BENCH_DIR=/path/to/media npx vitest run import.bench
 * TOMADA_BENCH_DIR holds the clips: every *.mp4/*.mov/*.mkv in it is imported
 * on its own, then the files named batch-* together. The copy step is a Node
 * file copy into a fresh workspace (the desktop app uses Tauri's copyFile).
 * It also times the engine's media_import sub-steps by running the same
 * commands it runs (sha256, ffprobe streams, ffprobe frame listing, audio
 * decode), so a slow import can be pinned to one of them.
 */
const BIN = env("TOMADA_MCP");
const DIR = env("TOMADA_BENCH_DIR");

interface Fs {
  mkdtemp(prefix: string): Promise<string>;
  mkdir(p: string, o?: { recursive: boolean }): Promise<unknown>;
  readdir(p: string): Promise<string[]>;
  copyFile(a: string, b: string): Promise<void>;
  rm(p: string, o: { recursive: boolean; force: boolean }): Promise<void>;
  realpath(p: string): Promise<string>;
  stat(p: string): Promise<{ size: number }>;
  writeFile(p: string, data: string): Promise<void>;
}
interface Spawned {
  stdout: { on(ev: "data", cb: (c: { length: number }) => void): void };
  on(ev: "close", cb: (code: number | null) => void): void;
}
interface Cp {
  spawn(cmd: string, args: string[], opts: { stdio: string[] }): Spawned;
}
interface Crypto {
  createHash(alg: string): { update(b: unknown): void; digest(enc: string): string };
}
interface FsSync {
  createReadStream(p: string, o?: { highWaterMark: number }): { on(ev: string, cb: (c?: unknown) => void): void };
}

const fmt = (ms: number) => (ms >= 1000 ? `${(ms / 1000).toFixed(2)} s` : `${ms.toFixed(0)} ms`);

describe.skipIf(!BIN || !DIR)("import bench (TOMADA_MCP + TOMADA_BENCH_DIR)", { timeout: 3_600_000 }, () => {
  let fs: Fs;
  let cp: Cp;
  let crypto: Crypto;
  let fsSync: FsSync;
  const out: string[] = [];
  const procs: NodeTransport[] = [];
  const roots: string[] = [];

  beforeAll(async () => {
    fs = await nodeModule<Fs>("node:fs/promises");
    cp = await nodeModule<Cp>("node:child_process");
    crypto = await nodeModule<Crypto>("node:crypto");
    fsSync = await nodeModule<FsSync>("node:fs");
  });

  afterAll(async () => {
    for (const t of procs) t.close();
    await Promise.all(procs.map((t) => t.exited));
    for (const r of roots) await fs.rm(r, { recursive: true, force: true });
    const text = out.join("\n");
    console.log(text);
    const file = env("TOMADA_BENCH_OUT");
    if (file) await fs.writeFile(file, text);
  });

  /** A fresh workspace, engine and project, so no hash is cached from an earlier run. */
  async function fresh() {
    const os = await nodeModule<{ tmpdir(): string }>("node:os");
    const root = await fs.realpath(await fs.mkdtemp(`${os.tmpdir()}/tomada-bench-`));
    roots.push(root);
    await fs.mkdir(`${root}/media`);
    const t = await spawnEngine(BIN!, root);
    procs.push(t);
    const client = new EngineClient(t, root, { timeoutMs: 1_800_000 });
    await client.connect();
    const project = await client.createProject({ name: "bench", folder: root });
    const importOne: ImportOne = async (projectId, source, step) => {
      const dest = `${root}/media/${source.name}`;
      await step("copying", () => fs.copyFile(source.path!, dest));
      return step("reading", () => client.importOne(projectId, { name: source.name, path: dest }, (_s, fn) => fn()));
    };
    return { importOne, projectId: project.id };
  }

  async function run(names: string[], limits: { copying: number; reading: number }) {
    const { importOne, projectId } = await fresh();
    const q = new ImportQueue(importOne, limits);
    clear();
    const done = new Promise<Extract<ImportEvent, { type: "batch" }>>((res) => q.subscribe((e) => e.type === "batch" && res(e)));
    q.enqueue(
      projectId,
      names.map((n) => ({ name: n, path: `${DIR}/${n}` })),
    );
    const batch = await done;
    expect(batch.failed).toEqual([]);
    const per = (name: string, step: string) => entries().find((e) => e.detail === name && e.name === step)?.duration ?? 0;
    return { batch, per };
  }

  function timeCmd(cmd: string, args: string[]): Promise<number> {
    const t = performance.now();
    return new Promise((res, rej) => {
      const p = cp.spawn(cmd, args, { stdio: ["ignore", "pipe", "ignore"] });
      p.stdout.on("data", () => {});
      p.on("close", (code) => (code === 0 ? res(performance.now() - t) : rej(new Error(`${cmd} exited ${code}`))));
    });
  }

  function timeSha(path: string): Promise<number> {
    const t = performance.now();
    const h = crypto.createHash("sha256");
    return new Promise((res) => {
      const s = fsSync.createReadStream(path, { highWaterMark: 1 << 20 });
      s.on("data", (c) => h.update(c));
      s.on("end", () => {
        h.digest("hex");
        res(performance.now() - t);
      });
    });
  }

  it("times each file on its own, step by step, with the engine's sub-steps", async () => {
    const files = (await fs.readdir(DIR!)).filter((n) => /\.(mp4|mov|mkv)$/i.test(n) && !n.startsWith("batch-")).sort();
    out.push("## Single files (engine mode, one at a time)", "", "| file | size | tile | copy | media_import | ready | sha256 | ffprobe streams | ffprobe frames | audio decode |", "|---|---|---|---|---|---|---|---|---|---|");
    for (const name of files) {
      const { per } = await run([name], LIMITS.engine);
      const size = (await fs.stat(`${DIR}/${name}`)).size;
      const tile = entries().find((e) => e.name === "import.tiles")?.duration ?? 0;
      const path = `${DIR}/${name}`;
      const sha = await timeSha(path);
      const streams = await timeCmd("ffprobe", ["-v", "error", "-show_streams", "-of", "json", path]);
      const frames = await timeCmd("ffprobe", ["-v", "error", "-select_streams", "v:0", "-show_entries", "frame=best_effort_timestamp", "-of", "csv=p=0", path]);
      const audio = await timeCmd("ffmpeg", ["-v", "error", "-i", path, "-map", "0:a:0", "-f", "f32le", "-"]).catch(() => 0);
      out.push(
        `| ${name} | ${(size / 1e6).toFixed(0)} MB | ${fmt(tile)} | ${fmt(per(name, "import.copy"))} | ${fmt(per(name, "import.read"))} | ${fmt(per(name, "import.ready"))} | ${fmt(sha)} | ${fmt(streams)} | ${fmt(frames)} | ${fmt(audio)} |`,
      );
    }
  });

  it("times a batch with the app's limits and fully serial", async () => {
    const batchFiles = (await fs.readdir(DIR!)).filter((n) => n.startsWith("batch-")).sort();
    if (batchFiles.length === 0) return;
    out.push("", `## Batch of ${batchFiles.length} files (engine mode)`, "", "| limits (copy/read) | total | first ready | median copy | median media_import | median wait for engine |", "|---|---|---|---|---|---|");
    for (const limits of [LIMITS.engine, { copying: 3, reading: 3 }, { copying: 1, reading: 1 }]) {
      const { batch } = await run(batchFiles, limits);
      const all = entries();
      const med = (step: string) => {
        const d = all.filter((e) => e.name === step).map((e) => e.duration).sort((a, b) => a - b);
        return d.length ? d[Math.floor(d.length / 2)]! : 0;
      };
      const firstReady = Math.min(...all.filter((e) => e.name === "import.ready").map((e) => e.duration));
      out.push(`| ${limits.copying}/${limits.reading} | ${fmt(batch.ms)} | ${fmt(firstReady)} | ${fmt(med("import.copy"))} | ${fmt(med("import.read"))} | ${fmt(med("import.wait.reading"))} |`);
    }
  });
});
