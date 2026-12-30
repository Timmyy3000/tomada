import { spawn } from "node:child_process";
import { expect, it } from "vitest";
import { codexProcess } from "../codexProcess";

it("outlives a Codex that takes no more input, and says why it stopped", async () => {
  const child = spawn(process.execPath, ["-e", "console.error('out of memory'); setInterval(() => {}, 1000)"], { stdio: ["pipe", "pipe", "pipe"] });
  const codex = codexProcess(child, process.platform === "win32");
  const ended = new Promise<string>((go) => codex.onClose(go));
  await new Promise((go) => child.stderr.once("data", go));
  // As a write does once the pipe's other end is gone.
  child.stdin.destroy(Object.assign(new Error("write EPIPE"), { code: "EPIPE" }));
  expect(await ended).toMatch(/^Codex stopped .*: out of memory$/);
  codex.write("{}");
});
