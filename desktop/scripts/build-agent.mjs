// Build the agent host (agent-host/main.ts) into one executable, under the name Tauri's sidecar expects:
// src-tauri/binaries/tomada-agent-<target triple>[.exe]. Usage: bun scripts/build-agent.mjs [aarch64-apple-darwin]
// Without a triple it is for this computer.
import { execFileSync } from "node:child_process";

const other = process.argv[2];
if (other && other !== "aarch64-apple-darwin") throw new Error(`no Bun target is known for ${other}`);
const triple = other ?? /host: (\S+)/.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))?.[1];
if (!triple) throw new Error("couldn't read the host triple from rustc -vV");
const out = `src-tauri/binaries/tomada-agent-${triple}${process.platform === "win32" ? ".exe" : ""}`;
// A release: the host ignores its developer environment overrides (TOMADA_CLAUDE, TOMADA_CODEX, TOMADA_CLAUDE_BUNDLED).
// It takes no settings from the folder it is started in: that can be a project's.
const own = ["--no-compile-autoload-dotenv", "--no-compile-autoload-bunfig"];
execFileSync("bun", ["build", "agent-host/main.ts", "--compile", ...own, "--minify", "--define", 'process.env.TOMADA_RELEASE="1"', "--outfile", out, ...(other ? ["--target=bun-darwin-arm64"] : [])], { stdio: "inherit" });
console.log(`Built ${out}`);
