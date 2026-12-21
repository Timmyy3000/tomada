// Build the agent host (agent-host/main.ts) into one executable, under the name Tauri's sidecar expects:
// src-tauri/binaries/tomada-agent-<host target triple>[.exe]. Usage: bun scripts/build-agent.mjs
import { execFileSync } from "node:child_process";

const triple = /host: (\S+)/.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))?.[1];
if (!triple) throw new Error("couldn't read the host triple from rustc -vV");
const out = `src-tauri/binaries/tomada-agent-${triple}${process.platform === "win32" ? ".exe" : ""}`;
// A release: the host ignores its developer environment overrides (TOMADA_CLAUDE, TOMADA_CODEX, TOMADA_CLAUDE_BUNDLED).
execFileSync("bun", ["build", "agent-host/main.ts", "--compile", "--minify", "--define", 'process.env.TOMADA_RELEASE="1"', "--outfile", out], { stdio: "inherit" });
console.log(`Built ${out}`);
