import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { createInterface } from "node:readline";
import type { CodexProcess } from "./codex";

/** A started Codex as the provider talks to it: lines in, lines out, and one reason why it ended. */
export function codexProcess(child: ChildProcessWithoutNullStreams, windows: boolean): CodexProcess {
  // Windows ends one program and leaves what it started, Codex itself among them behind npm's script.
  const kill = () => void (windows && child.pid ? spawn("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore", windowsHide: true }).on("error", () => child.kill()) : child.kill());
  const closers: ((reason: string) => void)[] = [];
  let closed = false;
  const close = (reason: string) => {
    if (closed) return;
    closed = true;
    closers.forEach((f) => f(reason));
  };
  child.on("error", (e) => close(`Codex couldn't start: ${e.message}`));
  // Written to as it ended: without a listener that would end the host too. Its exit says why it stopped.
  child.stdin.on("error", () => {
    if (child.exitCode === null && child.signalCode === null) kill();
  });
  // The last thing Codex said on stderr says why it stopped.
  let lastErr = "";
  createInterface({ input: child.stderr }).on("line", (l) => {
    if (l.trim()) lastErr = l.trim();
  });
  child.on("exit", (code) => close(`Codex stopped (exit ${code ?? "signal"})${lastErr ? `: ${lastErr}` : "."}`));
  const lines = createInterface({ input: child.stdout });
  return {
    write: (line) => {
      if (!closed) child.stdin.write(`${line}\n`);
    },
    onLine: (f) => lines.on("line", f),
    onClose: (f) => closers.push(f),
    kill,
  };
}
