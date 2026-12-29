import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { delimiter, isAbsolute, join } from "node:path";
import { createInterface } from "node:readline";
import { query } from "@anthropic-ai/claude-agent-sdk";
import { ClaudeProvider } from "./claude";
import { CodexProvider, type CodexProcess } from "./codex";
import { McpBridge } from "./bridge";
import { folderSettings } from "./folder";
import { AgentHost, type HostCommand, type HostOutput } from "./host";
import { rootProblem } from "./root";
import { programOf } from "./shim";

/*
 * The agent host process: commands in on stdin, the event stream out on stdout, one JSON object per line. The app
 * starts it once; it starts the user's installed Claude and Codex as chats need them.
 */

/** The first of `names` on PATH, as Windows or a shell would find it, but only in whole paths: any other is the project's folder. */
export function onPath(names: string[], fits: (file: string) => boolean = () => true, path = process.env.PATH ?? ""): string | null {
  for (const dir of path.split(delimiter)) {
    if (!isAbsolute(dir)) continue;
    for (const name of names) {
      const p = join(dir, name);
      if (existsSync(p) && fits(p)) return p;
    }
  }
  return null;
}

const windows = process.platform === "win32";

/**
 * A developer override from the environment. The sidecar build defines TOMADA_RELEASE, so a release ignores these.
 * The rest of a release's environment is what the app gives it: it starts the host natively with the whole
 * environment the app started with (src-tauri/src/sidecar.rs), so the webview can't set any of it.
 */
const devEnv = (name: string): string | undefined => (process.env.TOMADA_RELEASE === "1" ? undefined : process.env[name] || undefined);

/** The workspace, fixed for the host's life: `--root <folder>`, the open project's folder. */
const rootAt = process.argv.indexOf("--root");
const root = rootAt > 0 ? process.argv[rootAt + 1] : undefined;
const problem = root ? rootProblem(root) : "is missing";
if (!root || problem) {
  process.stderr.write(`tomada-agent: --root <folder> ${problem}.\n`);
  process.exit(2);
}

/** Both are looked for each time: people install them while Tomada runs, from the chat's own setup. */

/** The installed Claude: claude on PATH (TOMADA_CLAUDE in development). Never the SDK's own copy. */
const claudeExe = () => {
  const names = windows ? ["claude.exe", "claude.cmd"] : ["claude"];
  // One that can be started, also where an old one from npm that can't stands before it on the PATH.
  const found = devEnv("TOMADA_CLAUDE") ?? onPath(names, (p) => !/\.cmd$/i.test(programOf(p))) ?? onPath(names);
  return found && programOf(found);
};

/** The installed Codex: TOMADA_CODEX, or codex on PATH. */
const codexExe = () => devEnv("TOMADA_CODEX") ?? onPath(windows ? ["codex.exe", "codex.cmd"] : ["codex"]);

function startCodex(): CodexProcess {
  const exe = codexExe();
  if (!exe) throw new Error("Codex isn't installed (not found on PATH).");
  // An npm install is a .cmd shim, which only a shell runs: quoted, for a path with spaces. The arguments are fixed.
  const shim = windows && exe.toLowerCase().endsWith(".cmd");
  const child = spawn(shim ? `"${exe}"` : exe, ["app-server"], { stdio: ["pipe", "pipe", "pipe"], shell: shim, windowsHide: true });
  const closers: ((reason: string) => void)[] = [];
  let closed = false;
  const close = (reason: string) => {
    if (closed) return;
    closed = true;
    closers.forEach((f) => f(reason));
  };
  child.on("error", (e) => close(`Codex couldn't start: ${e.message}`));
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
    // Windows ends one program and leaves what it started, Codex itself among them behind npm's script.
    kill: () => void (windows && child.pid ? spawn("taskkill", ["/PID", String(child.pid), "/T", "/F"], { stdio: "ignore", windowsHide: true }).on("error", () => child.kill()) : child.kill()),
  };
}

const out = (o: HostOutput) => process.stdout.write(`${JSON.stringify(o)}\n`);
// Tomada's MCP is the host's own local endpoint; its tool calls go to the app, which runs them on an engine.
const bridge = new McpBridge(out);
await bridge.listen();
const host = new AgentHost(
  { claude: new ClaudeProvider(query, devEnv("TOMADA_CLAUDE_BUNDLED") === "1" ? undefined : claudeExe), codex: new CodexProvider(startCodex, () => codexExe() !== null) },
  out,
  // Each session gets its own endpoint from the bridge.
  { cwd: root, mcp: null },
  bridge,
  () => folderSettings(root),
);

createInterface({ input: process.stdin })
  .on("line", (line) => {
    let c: HostCommand;
    try {
      c = JSON.parse(line);
    } catch {
      return;
    }
    // Not awaited: an approval or an interrupt must reach a turn that is still running.
    void host.handle(c);
  })
  .on("close", () => {
    host.closeAll();
    bridge.close();
    process.exit(0);
  });
