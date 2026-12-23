import { spawnSync } from "node:child_process";
import { closeSync, existsSync, fsyncSync, mkdirSync, mkdtempSync, openSync, readFileSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { ensure } from "./ffmpeg.js";
import { words } from "./main.js";
import { ask, engine, home, onPath, VERSION } from "./system.js";

/*
 * The agents' own commands change their settings (claude mcp add, codex mcp add): they know the file, its other
 * writers and its comments. This side looks first, asks, and remembers what it put and what was there. An entry that
 * was there is replaced only after a rehearsal in a folder of its own has shown that the agent's command can put it
 * back exactly.
 */

const NAME = "tomada";
const WINDOWS = process.platform === "win32";
const agentProgram = (name) => onPath(name, WINDOWS ? [".exe", ".cmd"] : [""]);

function run(program, args, { input, env } = {}) {
  // Windows starts a .cmd only through its shell, which takes one line.
  const shell = program.endsWith(".cmd");
  const quoted = (a) => (/^[\w@./:=\\-]+$/.test(a) ? a : `"${a.replaceAll('"', '\\"')}"`);
  const options = { encoding: "utf8", input: input ?? "", windowsHide: true, timeout: 180000, env: { ...process.env, ...env } };
  const said = shell ? spawnSync(`"${program}" ${args.map(quoted).join(" ")}`, { ...options, shell: true }) : spawnSync(program, args, options);
  if (said.error) throw new Error(`${program} didn't run: ${said.error.message}`);
  return { ok: said.status === 0, out: said.stdout, text: `${said.stdout}\n${said.stderr}`.trim() };
}

function must(program, args, options) {
  const said = run(program, args, options);
  if (!said.ok) throw new Error(`"${args.slice(0, 3).join(" ")}" was refused: ${said.text}`);
}

/** How an agent starts this very version. Fixed to the version: nothing changes by itself. */
export function starter(root) {
  const exact = `tomada@${VERSION}`;
  const end = root ? ["--root", root] : [];
  const bun = !!process.versions.bun || /^bun\//.test(process.env.npm_config_user_agent ?? "");
  if (!WINDOWS) return bun ? { command: "bunx", args: [exact, ...end], env: {} } : { command: "npx", args: ["-y", exact, ...end], env: {} };
  // On Windows `npx` is a script, which only the shell runs, and the shell looks in the project's folder first and takes
  // an & in a folder's name for the end of the command. So programs by their whole path, and no shell.
  const env = { NoDefaultCurrentDirectoryInExePath: "1" };
  const bunx = onPath("bunx");
  if (bun && bunx) return { command: bunx, args: [exact, ...end], env };
  const npm = process.env.npm_execpath;
  const beside = [npm && dirname(npm), join(dirname(process.execPath), "node_modules", "npm", "bin")];
  const npx = beside.map((dir) => dir && join(dir, "npx-cli.js")).find((file) => file && existsSync(file));
  if (!npx || process.versions.bun) throw new Error("npm's own npx wasn't found, which starts Tomada for your agent. Install Node from https://nodejs.org, then run: npx tomada setup");
  return { command: realpathSync(process.execPath), args: [realpathSync(npx), "-y", exact, ...end], env };
}

const envFlags = (env, flag) => Object.entries(env ?? {}).flatMap(([k, v]) => [flag, `${k}=${v}`]);

const AGENTS = {
  claude: {
    title: "Claude Code",
    file: (env = process.env) => join(env.CLAUDE_CONFIG_DIR || homedir(), ".claude.json"),
    read(program, env) {
      const file = this.file({ ...process.env, ...env });
      return existsSync(file) ? (JSON.parse(readFileSync(file, "utf8")).mcpServers?.[NAME] ?? null) : null;
    },
    remove: (program, env) => must(program, ["mcp", "remove", "--scope", "user", NAME], { env }),
    add: (program, { command, args, env: own }, env) => must(program, ["mcp", "add", "--scope", "user", NAME, ...envFlags(own, "--env"), "--", command, ...args], { env }),
    restore: (program, before, env) => must(program, ["mcp", "add-json", "--scope", "user", NAME, "-"], { input: JSON.stringify(before), env }),
    /** A folder that holds this entry and nothing else, and the environment that points the agent to it. */
    copy(dir, entry) {
      writeFileSync(join(dir, ".claude.json"), JSON.stringify({ mcpServers: { [NAME]: entry } }), { mode: 0o600 });
      return { CLAUDE_CONFIG_DIR: dir };
    },
    /** What a copy holds, to compare before and after. */
    holds(program, env) {
      return this.read(program, env);
    },
  },
  codex: {
    title: "Codex",
    file: (env = process.env) => join(env.CODEX_HOME || join(homedir(), ".codex"), "config.toml"),
    read(program, env) {
      const said = run(program, ["mcp", "get", NAME, "--json"], { env });
      if (said.ok) return JSON.parse(said.out);
      if (/No MCP server named/i.test(said.text)) return null;
      throw new Error(`Codex can't read its settings: ${said.text}`);
    },
    remove: (program, env) => must(program, ["mcp", "remove", NAME], { env }),
    add: (program, { command, args, env: own }, env) => must(program, ["mcp", "add", NAME, ...envFlags(own, "--env"), "--", command, ...args], { env }),
    restore(program, before, env) {
      const { type, command, args = [], env: own, url, bearer_token_env_var: key } = before.transport;
      if (type === "stdio") must(program, ["mcp", "add", NAME, ...envFlags(own, "--env"), "--", command, ...args], { env });
      else must(program, ["mcp", "add", NAME, "--url", url, ...(key ? ["--bearer-token-env-var", key] : [])], { env });
    },
    copy(dir) {
      writeFileSync(join(dir, "config.toml"), readFileSync(this.file()), { mode: 0o600 });
      return { CODEX_HOME: dir };
    },
    // Its lines in any order: an entry put back may stand elsewhere in the file. What Codex's --json leaves out, and a
    // comment inside the entry, count too.
    holds(program, env) {
      return [this.read(program, env), readFileSync(this.file({ ...process.env, ...env }), "utf8").split(/\r?\n/).filter((l) => l.trim()).sort()];
    },
  },
};

const inside = (entry) => entry?.transport ?? entry ?? {};

/** What an entry starts, in words. Never its environment or headers: those can hold keys. */
function says(entry) {
  const { command, args, url } = inside(entry);
  return url ?? [command, ...(args ?? [])].join(" ");
}

/** What else an entry sets, by name alone. */
function besides(entry) {
  const { type, command, args, url, env, ...more } = inside(entry);
  const own = entry?.transport ? Object.fromEntries(Object.entries(entry).filter(([k]) => !["name", "transport", "disabled_reason"].includes(k))) : {};
  const set = Object.entries({ ...more, ...own }).filter(([k, v]) => v !== null && v !== undefined && !(k === "enabled" && v === true) && !(Array.isArray(v) && !v.length));
  return [...Object.keys(env ?? {}).map((k) => `the variable ${k}`), ...set.map(([k, v]) => (k === "enabled" ? "that it is switched off" : k))];
}

/** Why an entry that is there couldn't be put back later, or null. Tried in a copy; the agent's own settings aren't touched. */
function rehearse(agent, program, entry, { there = true } = {}) {
  const dir = mkdtempSync(join(home(), "rehearsal-"));
  try {
    const env = agent.copy(dir, entry);
    const was = there ? agent.holds(program, env) : null;
    if (agent.read(program, env)) agent.remove(program, env);
    agent.restore(program, entry, env);
    const now = there ? agent.holds(program, env) : agent.read(program, env);
    return isDeepStrictEqual(now, there ? was : entry) ? null : "its own command would leave out some of it";
  } catch (e) {
    return /inside a Claude Code session/i.test(e.message) ? "SESSION" : e.message;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const stateFile = () => join(home(), "setup.json");

/** What was put into each agent's settings, and what had been there. A file that can't be read is never taken for none. */
function state() {
  if (!existsSync(stateFile())) return {};
  try {
    return JSON.parse(readFileSync(stateFile(), "utf8"));
  } catch (e) {
    throw new Error(`${stateFile()} can't be read, and it can hold an entry of yours to put back: ${e.message}`);
  }
}

/** Whole or not at all, and only for this user: an entry that was there before can hold a key. */
function remember(now) {
  const file = `${stateFile()}.${process.pid}`;
  const to = openSync(file, "w", 0o600);
  try {
    writeFileSync(to, JSON.stringify(now, null, 2));
    fsyncSync(to);
  } finally {
    closeSync(to);
  }
  renameSync(file, stateFile());
}

/** One setup at a time. */
async function alone(work) {
  mkdirSync(home(), { recursive: true });
  const lock = join(home(), "setup.lock");
  for (let tries = 0; ; tries++) {
    try {
      writeFileSync(lock, String(process.pid), { flag: "wx" });
      break;
    } catch (e) {
      if (e.code !== "EEXIST" || tries) throw e.code === "EEXIST" ? new Error("another setup is running. Wait until it has ended") : e;
      const pid = Number(readFileSync(lock, "utf8"));
      let runs = true;
      try {
        process.kill(pid, 0);
      } catch (gone) {
        runs = gone.code === "EPERM";
      }
      if (runs && pid) throw new Error(`another setup is running (process ${pid}). Wait until it has ended`);
      // It was broken off.
      rmSync(lock, { force: true });
    }
  }
  try {
    return await work();
  } finally {
    rmSync(lock, { force: true });
  }
}

const TERMINAL = (command) => `Claude Code doesn't let an agent put back an entry. Run this yourself in an ordinary terminal: ${command}`;

export async function setup(args) {
  const said = words(args, { flags: ["yes", "undo", "dry-run"], values: ["root"], names: Object.keys(AGENTS) });
  if (said.undo) return alone(() => undo(said));
  // Before anything is changed: an agent must not be given a server that can't start here.
  engine();
  const root = said.root && resolve(said.root);
  if (root && !(existsSync(root) && statSync(root).isDirectory())) throw new Error(`${root} isn't a folder`);
  if (root && WINDOWS && /[%"!^]/.test(root)) throw new Error(`Windows' shell can't be given a folder with %, ! or ^ in its name safely: ${root}. Rename it, or leave out --root and start your agent in it`);
  return alone(() => connect(said, starter(root)));
}

async function connect(said, put) {
  const wanted = said.names.length ? said.names : Object.keys(AGENTS);
  const here = wanted.filter((name) => agentProgram(name));
  for (const name of said.names) if (!here.includes(name)) throw new Error(`${AGENTS[name].title} isn't installed (no ${name} on PATH)`);
  if (!here.length) throw new Error("neither Claude Code nor Codex is installed (no claude or codex on PATH). Install one, then run this again");

  let changed = 0;
  let refused = 0;
  for (const name of here) {
    const agent = AGENTS[name];
    const program = agentProgram(name);
    const now = agent.read(program);
    console.log(`\n${agent.title}`);
    if (now && says(now) === says(put)) {
      console.log(`  It has this already: ${says(now)}`);
      continue;
    }
    const mine = state()[name];
    const ours = !!mine && isDeepStrictEqual(now, mine.put);
    // An entry that waits to be put back is never given up for a newer one.
    if (now && mine?.before && !ours) {
      console.log(`  Left alone: ${NAME} was changed since the last setup, and what was there before that is still kept.\n  Remove ${NAME} from ${agent.file()} yourself, then run this again.`);
      refused++;
      continue;
    }
    if (now && !ours) {
      const why = rehearse(agent, program, now);
      if (why) {
        console.log(`  Left alone: there is a server called ${NAME} already, which starts: ${says(now)}
  ${why === "SESSION" ? TERMINAL("npx tomada setup") : `It couldn't be put back exactly by --undo (${why}). Remove or rename it in ${agent.file()} yourself, then run this again.`}`);
        refused++;
        continue;
      }
    }
    const lost = ours ? [] : besides(now);
    console.log(`  File    ${agent.file()}, for all your projects
  Now     ${now ? `${NAME} starts: ${says(now)}` : `no server called ${NAME}`}${lost.length ? `\n          and sets ${lost.join(", ")}, which the new one doesn't` : ""}
  Then    ${NAME} starts: ${says(put)}
  Stays   everything else in it. npx tomada setup --undo takes this back`);
    if (said["dry-run"]) continue;
    if (!(await ask(now ? "Replace it?" : "Add it?", said.yes))) {
      refused++;
      continue;
    }
    // Before the first change, so that whatever happens then can be undone.
    const before = mine ? (ours || !now ? mine.before : now) : now;
    remember({ ...state(), [name]: { put: null, before } });
    if (now) agent.remove(program);
    agent.add(program, put);
    const is = agent.read(program);
    if (says(is) !== says(put)) throw new Error(`${agent.title} doesn't show the new entry. See ${agent.file()}`);
    remember({ ...state(), [name]: { put: is, before } });
    changed++;
    console.log("  Done. It counts from the agent's next start.");
  }
  if (said["dry-run"]) return refused ? 1 : 0;
  console.log();
  await ensure({ yes: said.yes });
  if (changed) {
    // The first start downloads this version once more under its exact name, and agents don't wait long for a server.
    const program = onPath(put.command) ?? put.command;
    const tried = run(program, [...put.args.slice(0, put.args.findIndex((a) => a.startsWith("tomada@")) + 1), "--version"], { env: put.env });
    if (!tried.ok || !tried.out.includes(VERSION)) throw new Error(`the entry is there, but its command doesn't work yet: ${tried.text}`);
    console.log(`\nTry it: open your agent in a folder with a video and say "Use Tomada to cut the first two seconds and show me a frame."`);
  }
  return refused ? 1 : 0;
}

async function undo(said) {
  const all = state();
  const names = (said.names.length ? said.names : Object.keys(AGENTS)).filter((name) => all[name]);
  if (!names.length) {
    console.log("There is nothing to undo: npx tomada setup hasn't changed anything here.");
    return 0;
  }
  let refused = 0;
  for (const name of names) {
    const agent = AGENTS[name];
    const program = agentProgram(name);
    if (!program) throw new Error(`${agent.title} isn't on PATH any more, so its settings can't be changed`);
    const { put, before } = all[name];
    const now = agent.read(program);
    console.log(`\n${agent.title}`);
    // A setup that was broken off left either what was there, ours, or nothing.
    const done = isDeepStrictEqual(now, before);
    if (now && !done && !(put ? isDeepStrictEqual(now, put) : says(now).includes(`${NAME}@`))) {
      console.log(`  Left alone: ${NAME} was changed since, and starts: ${says(now)}${besides(now).length ? `\n  It sets ${besides(now).join(", ")}.` : ""}
  To go back all the same, remove ${NAME} from ${agent.file()} yourself, then run this again.${before ? " What was there before is still kept." : ""}`);
      refused++;
      continue;
    }
    console.log(`  Now     ${now ? `${NAME} starts: ${says(now)}` : `no server called ${NAME}`}\n  Then    ${before ? `${NAME} starts: ${says(before)}` : `no server called ${NAME}`}`);
    if (said["dry-run"]) continue;
    if (!done) {
      const why = before && rehearse(agent, program, before, { there: false });
      if (why) {
        console.log(`  Nothing was changed. ${why === "SESSION" ? TERMINAL("npx tomada setup --undo") : `What was there can't be put back: ${why}. It is kept in ${stateFile()}`}`);
        refused++;
        continue;
      }
      if (!(await ask("Change it back?", said.yes))) {
        refused++;
        continue;
      }
      if (now) agent.remove(program);
      if (before) agent.restore(program, before);
      if (!isDeepStrictEqual(agent.read(program), before)) throw new Error(`${agent.title} doesn't show the entry that was there. It is kept in ${stateFile()}`);
    }
    // Only now is it given up.
    const { [name]: _, ...rest } = state();
    remember(rest);
    console.log("  Done.");
  }
  return refused ? 1 : 0;
}
