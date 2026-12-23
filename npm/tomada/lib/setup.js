import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { delimiter, join, resolve } from "node:path";
import { ensure } from "./ffmpeg.js";
import { words } from "./main.js";
import { ask, engine, home, VERSION } from "./system.js";

/*
 * The agents' own commands change their settings (claude mcp add, codex mcp add): they know the file, its other
 * writers and its comments. This side looks first, asks, and remembers what it put and what was there.
 */

const NAME = "tomada";
const WINDOWS = process.platform === "win32";

/** A program on PATH, as the system would find it. */
export function onPath(name, path = process.env.PATH ?? "") {
  const ends = WINDOWS ? [".exe", ".cmd"] : [""];
  for (const dir of path.split(delimiter).filter(Boolean)) {
    for (const end of ends) {
      const file = join(dir, name + end);
      try {
        if (statSync(file).isFile()) return file;
      } catch {
        // Not here.
      }
    }
  }
  return null;
}

function run(program, args, input) {
  // Windows starts a .cmd only through its shell, which takes one line.
  const shell = program.endsWith(".cmd");
  const quoted = (a) => (/^[\w@./:=\\-]+$/.test(a) ? a : `"${a.replaceAll('"', '\\"')}"`);
  const options = { encoding: "utf8", input: input ?? "", windowsHide: true, timeout: 180000 };
  const said = shell ? spawnSync(`"${program}" ${args.map(quoted).join(" ")}`, { ...options, shell: true }) : spawnSync(program, args, options);
  if (said.error) throw new Error(`${program} didn't run: ${said.error.message}`);
  return { ok: said.status === 0, out: said.stdout, text: `${said.stdout}\n${said.stderr}`.trim() };
}

function must(program, args, input) {
  const said = run(program, args, input);
  if (!said.ok) throw new Error(`${args.slice(0, 3).join(" ")} was refused: ${said.text}`);
}

/** How an agent starts this very version, with whatever started it now. Fixed to the version: nothing changes by itself. */
export function starter(root) {
  const bun = !!process.versions.bun || /^bun\//.test(process.env.npm_config_user_agent ?? "");
  const words = bun ? ["bunx", `tomada@${VERSION}`] : ["npx", "-y", `tomada@${VERSION}`];
  if (WINDOWS && !onPath(words[0])?.endsWith(".exe")) words.unshift("cmd", "/c");
  if (root) words.push("--root", root);
  return { command: words[0], args: words.slice(1) };
}

const claudeFile = () => join(process.env.CLAUDE_CONFIG_DIR || homedir(), ".claude.json");
const codexFile = () => join(process.env.CODEX_HOME || join(homedir(), ".codex"), "config.toml");

const AGENTS = {
  claude: {
    title: "Claude Code",
    file: claudeFile,
    read() {
      if (!existsSync(claudeFile())) return null;
      return JSON.parse(readFileSync(claudeFile(), "utf8")).mcpServers?.[NAME] ?? null;
    },
    remove: (program) => must(program, ["mcp", "remove", "--scope", "user", NAME]),
    add: (program, { command, args }) => must(program, ["mcp", "add", "--scope", "user", NAME, "--", command, ...args]),
    restore: (program, before) => must(program, ["mcp", "add-json", "--scope", "user", NAME, "-"], JSON.stringify(before)),
  },
  codex: {
    title: "Codex",
    file: codexFile,
    read(program) {
      const said = run(program, ["mcp", "get", NAME, "--json"]);
      if (said.ok) return JSON.parse(said.out);
      if (/No MCP server named/i.test(said.text)) return null;
      throw new Error(`Codex can't read its settings: ${said.text}`);
    },
    remove: (program) => must(program, ["mcp", "remove", NAME]),
    add: (program, { command, args }) => must(program, ["mcp", "add", NAME, "--", command, ...args]),
    restore(program, before) {
      const { type, command, args = [], env, url, bearer_token_env_var: key } = before.transport;
      if (type === "stdio") must(program, ["mcp", "add", NAME, ...Object.entries(env ?? {}).flatMap(([k, v]) => ["--env", `${k}=${v}`]), "--", command, ...args]);
      else must(program, ["mcp", "add", NAME, "--url", url, ...(key ? ["--bearer-token-env-var", key] : [])]);
    },
  },
};

/** What an entry starts, in words. Never its environment or headers: those can hold keys. */
function says(entry) {
  const { command, args, url } = entry.transport ?? entry;
  return url ?? [command, ...(args ?? [])].join(" ");
}

const stateFile = () => join(home(), "setup.json");
function state() {
  try {
    return JSON.parse(readFileSync(stateFile(), "utf8"));
  } catch {
    return {};
  }
}
function remember(now) {
  mkdirSync(home(), { recursive: true });
  // Only for this user: an entry that was there before can hold a key.
  writeFileSync(stateFile(), JSON.stringify(now, null, 2), { mode: 0o600 });
}

export async function setup(args) {
  const said = words(args, { flags: ["yes", "undo", "dry-run"], values: ["root"], names: Object.keys(AGENTS) });
  if (said.undo) return undo(said);
  // Before anything is changed: an agent must not be given a server that can't start here.
  engine();
  const root = said.root && resolve(said.root);
  if (root && !(existsSync(root) && statSync(root).isDirectory())) throw new Error(`${root} isn't a folder`);
  const wanted = said.names.length ? said.names : Object.keys(AGENTS);
  const here = wanted.filter((name) => onPath(name));
  for (const name of said.names) if (!here.includes(name)) throw new Error(`${AGENTS[name].title} isn't installed (no ${name} on PATH)`);
  if (!here.length) throw new Error("neither Claude Code nor Codex is installed (no claude or codex on PATH). Install one, then run this again");

  const put = starter(root);
  let changed = 0;
  let refused = false;
  for (const name of here) {
    const agent = AGENTS[name];
    const program = onPath(name);
    const now = agent.read(program);
    console.log(`\n${agent.title}`);
    if (now && says(now) === says(put)) {
      console.log(`  It has this already: ${says(now)}`);
      continue;
    }
    console.log(`  File    ${agent.file()}, for all your projects
  Now     ${now ? `${NAME} starts: ${says(now)}` : `no server called ${NAME}`}
  Then    ${NAME} starts: ${says(put)}
  Stays   everything else in it. npx tomada setup --undo takes this back`);
    if (said["dry-run"]) continue;
    if (!(await ask(now ? "Replace it?" : "Add it?", said.yes))) {
      refused = true;
      continue;
    }
    const all = state();
    // Of several setups in a row, what was there before the first is what an undo brings back.
    const mine = now && all[name] && says(all[name].put) === says(now);
    all[name] = { put, before: mine ? all[name].before : now };
    remember(all);
    if (now) agent.remove(program);
    try {
      agent.add(program, put);
    } catch (e) {
      if (now) agent.restore(program, now);
      throw e;
    }
    if (says(agent.read(program) ?? {}) !== says(put)) throw new Error(`${agent.title} doesn't show the new entry. See ${agent.file()}`);
    changed++;
    console.log("  Done. It counts from the agent's next start.");
  }
  if (said["dry-run"]) return 0;
  console.log();
  await ensure({ yes: said.yes });
  if (changed) {
    // The first start downloads this version once more under its exact name, and agents don't wait long for a server.
    const program = onPath(put.command) ?? put.command;
    const tried = run(program, [...put.args.slice(0, put.args.findIndex((a) => a.startsWith("tomada@")) + 1), "--version"]);
    if (!tried.ok || !tried.out.includes(VERSION)) throw new Error(`the entry is there, but its command doesn't work yet: ${tried.text}`);
    console.log(`\nTry it: open your agent in a folder with a video and say "Use Tomada to cut the first two seconds and show me a frame."`);
  }
  return refused && !changed ? 1 : 0;
}

async function undo(said) {
  const all = state();
  const names = (said.names.length ? said.names : Object.keys(AGENTS)).filter((name) => all[name]);
  if (!names.length) {
    console.log("There is nothing to undo: npx tomada setup hasn't changed anything here.");
    return 0;
  }
  for (const name of names) {
    const agent = AGENTS[name];
    const program = onPath(name);
    if (!program) throw new Error(`${agent.title} isn't on PATH any more, so its settings can't be changed`);
    const { put, before } = all[name];
    const now = agent.read(program);
    console.log(`\n${agent.title}`);
    if (now && says(now) !== says(put)) {
      console.log(`  Left alone: ${NAME} was changed since, and starts: ${says(now)}`);
    } else {
      console.log(`  Now     ${now ? `${NAME} starts: ${says(now)}` : `no server called ${NAME}`}\n  Then    ${before ? `${NAME} starts: ${says(before)}` : `no server called ${NAME}`}`);
      if (said["dry-run"]) continue;
      if (!(await ask("Change it back?", said.yes))) continue;
      if (now) agent.remove(program);
      if (before) agent.restore(program, before);
      console.log("  Done.");
    }
    if (said["dry-run"]) continue;
    delete all[name];
    remember(all);
  }
  return 0;
}
