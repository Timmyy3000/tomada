import { spawnSync } from "node:child_process";
import { closeSync, existsSync, fsyncSync, mkdirSync, mkdtempSync, openSync, readFileSync, renameSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { clear, copy, place } from "./copy.js";
import { ensure, find, pair, folder } from "./ffmpeg.js";
import { words } from "./main.js";
import { ask, byHand, engine, home, onPath, outside, real, remove } from "./system.js";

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
  const options = { encoding: "utf8", input: input ?? "", windowsHide: true, timeout: 180000, env: { ...outside(), ...env } };
  const said = shell ? spawnSync(`"${program}" ${args.map(quoted).join(" ")}`, { ...options, shell: true }) : spawnSync(program, args, options);
  if (said.error) throw new Error(`${program} didn't run: ${said.error.message}`);
  return { ok: said.status === 0, out: said.stdout, text: `${said.stdout}\n${said.stderr}`.trim() };
}

function must(program, args, options) {
  const said = run(program, args, options);
  if (!said.ok) throw new Error(`"${args.slice(0, 3).join(" ")}" was refused: ${said.text}`);
}

/**
 * How an agent starts this very version: the copy of its engine, and nothing before it. FFmpeg by its whole path too, as
 * it was found: an agent started from a menu can have a shorter PATH than this terminal. Where there is none yet, the
 * place a download goes to.
 */
async function entry(root) {
  const { use } = await find();
  const { ffmpeg, ffprobe } = use ?? pair(folder());
  return { command: place(), args: root ? ["--root", root] : [], env: { TOMADA_FFMPEG: ffmpeg, TOMADA_FFPROBE: ffprobe } };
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
    at: (dir) => ({ CLAUDE_CONFIG_DIR: dir }),
    copy(dir, entry) {
      writeFileSync(join(dir, ".claude.json"), JSON.stringify({ mcpServers: { [NAME]: entry } }), { mode: 0o600 });
      return this.at(dir);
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
    at: (dir) => ({ CODEX_HOME: dir }),
    copy(dir) {
      writeFileSync(join(dir, "config.toml"), readFileSync(this.file()), { mode: 0o600 });
      return this.at(dir);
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

/** Whether an entry does what `put` would. A variable somebody added doesn't matter. */
const does = (entry, put) => says(entry) === says(put) && Object.entries(put.env).every(([k, v]) => inside(entry).env?.[k] === v);

/** Whether an entry looks like one of this command: the engine's copy, or npx or bunx in versions up to 0.7.1. */
const looksOurs = (entry) => /^engine-/.test(basename(dirname(inside(entry).command ?? ""))) || says(entry).includes(`${NAME}@`);

/** What else an entry sets, by name alone. */
function besides(entry, put) {
  const { type, command, args, url, env, ...more } = inside(entry);
  const own = entry?.transport ? Object.fromEntries(Object.entries(entry).filter(([k]) => !["name", "transport", "disabled_reason"].includes(k))) : {};
  const set = Object.entries({ ...more, ...own }).filter(([k, v]) => v !== null && v !== undefined && !(k === "enabled" && v === true) && !(Array.isArray(v) && !v.length));
  return [...Object.keys(env ?? {}).filter((k) => !(k in (put?.env ?? {}))).map((k) => `the variable ${k}`), ...set.map(([k, v]) => (k === "enabled" ? "that it is switched off" : k))];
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
    remove(dir);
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

/** A settings file by where its folder really is: a folder can be spelled through a link, or in other letters. */
const whereIs = (file) => join(real(dirname(file)), basename(file));

/**
 * Where an agent's note is: under its name, and for a second settings file (CLAUDE_CONFIG_DIR, CODEX_HOME) under that
 * too. Up to 0.7.1 a note didn't say which file it was for: it is this one's only if it fits what is in there.
 */
function noteOf(name, now) {
  const [all, file] = [state(), whereIs(AGENTS[name].file())];
  const own = Object.keys(all).find((key) => (key === name || key.startsWith(`${name} `)) && all[key].file && whereIs(all[key].file) === file);
  if (own) return own;
  const first = all[name];
  const fits = first && !first.file && (first.put ? isDeepStrictEqual(now(), first.put) : !now() || looksOurs(now()));
  return !first || fits ? name : `${name} ${file}`;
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
      remove(lock);
    }
  }
  try {
    return await work();
  } finally {
    remove(lock);
  }
}

const TERMINAL = (command) => `Claude Code doesn't let an agent put back an entry, only an ordinary terminal does. So ${byHand(command)}`;

export async function setup(args) {
  const said = words(args, { flags: ["yes", "undo", "dry-run", "print"], values: ["root"], names: Object.keys(AGENTS) });
  if (said.print && (said.undo || said["dry-run"] || said.names.length)) throw new Error("--print goes with --root alone: it changes no agent's settings");
  if (said.undo) return alone(() => undo(said));
  // Before anything is changed: an agent must not be given a server that can't start here.
  engine();
  const root = said.root && resolve(said.root);
  if (root && !(existsSync(root) && statSync(root).isDirectory())) throw new Error(`${root} isn't a folder`);
  const put = await entry(root);
  if (said.print) return alone(() => print(put));
  if (WINDOWS) {
    if (/[%"!^]/.test(root ?? "")) throw new Error(`Windows' shell can't be given a folder with %, ! or ^ in its name safely: ${root}. Rename it, or leave out --root and start your agent in it`);
    const odd = [put.command, ...Object.values(put.env)].find((path) => /[%"!^]/.test(path));
    if (odd) throw new Error(`Windows' shell can't be given a path with %, ! or ^ in it safely: ${odd}. ${odd === put.command ? "TOMADA_NPM_HOME can name another folder" : "TOMADA_FFMPEG and TOMADA_FFPROBE can name another FFmpeg"}`);
  }
  return alone(() => connect(said, put));
}

/**
 * What Tomada sends, said to the person before anything is. An engine sends nothing until it was said. Only where
 * somebody reads it: not to an agent that runs this, nor into a file. An engine from before 0.9.0 sends nothing.
 */
function notice(to) {
  // Some agents run a program in a terminal of their own.
  const agent = ["CLAUDECODE", "CODEX_SANDBOX", "CODEX_THREAD_ID", "CURSOR_AGENT", "GEMINI_CLI", "AI_AGENT"].some((name) => process.env[name]);
  if (!to.isTTY || agent || !existsSync(place())) return;
  const ask = (...args) => spawnSync(place(), ["telemetry", ...args], { cwd: home(), encoding: "utf8", timeout: 10000, windowsHide: true, stdio: ["ignore", "pipe", "ignore"] });
  let now;
  try {
    now = JSON.parse(ask("status", "--json").stdout);
  } catch {
    return;
  }
  if (now.notice_shown !== false || now.forced_off || (!now.usage && !now.feedback)) return;
  to.write(`\nTomada sends anonymous usage counts, at most once a day: its version, your system, which agent program used it.
And your agent can report problems with Tomada in a short text. It is cleaned of names and paths, but it is free text.
To turn it off${process.platform === "win32" ? ", in PowerShell" : ""}: ${process.platform === "win32" ? "& " : ""}"${place()}" telemetry off
Everything that is sent: https://github.com/Timmyy3000/tomada/blob/main/docs/telemetry.md\n`);
  ask("notice-shown");
}

/** For an MCP client that isn't known here: the entry alone on the output, so that it can be piped, and a note that its engine is given away. */
function print(put) {
  copy();
  const printed = state().printed ?? [];
  if (!printed.includes(put.command)) remember({ ...state(), printed: [...printed, put.command] });
  console.log(JSON.stringify({ mcpServers: { [NAME]: put } }, null, 2));
  console.error(`\nPut this into the settings of your MCP client. Nothing else was changed.${existsSync(put.env.TOMADA_FFMPEG) ? "" : `\nThere is no FFmpeg yet that will do, and media can't be read without it. To get one, ${byHand("ffmpeg")}. Then print the entry again`}
After an update of Tomada, print it again. setup --undo takes back everything: the engine this starts, and what setup gave to Claude Code or Codex.`);
  notice(process.stderr);
  return 0;
}

/** Undo for what was printed: whether a client still has it can't be seen from here, so it is said and asked. Whether that was agreed to. */
async function unprint(said) {
  const { printed = [], ...rest } = state();
  const there = printed.filter((command) => existsSync(command));
  if (there.length) {
    console.log(`\nAnother MCP client (setup --print)
  Now     a client you gave the printed entry to starts: ${there.join(", ")}
  Then    it is removed, unless an agent here uses it too. Take the entry out of such a client first: it can't start Tomada then`);
    if (said["dry-run"]) return true;
    if (!(await ask("Remove it?", said.yes))) return false;
  }
  if (printed.length && !said["dry-run"]) remember(rest);
  return true;
}

/** Remove the engines that no agent is given any more, and say which can't be removed now. */
function clearCopies(also = []) {
  // What is noted, and what the settings say now: somebody can have changed either.
  const given = Object.values(state()).flatMap(({ put, before }) => [put, before]);
  try {
    for (const [name, agent] of Object.entries(AGENTS)) if (agentProgram(name)) given.push(agent.read(agentProgram(name)));
    for (const { name, file } of state().restored ?? []) if (existsSync(file) && agentProgram(name)) given.push(AGENTS[name].read(agentProgram(name), AGENTS[name].at(dirname(file))));
  } catch (e) {
    // They could name any of them.
    console.log(`\nCopies of the engine that nothing uses any more were left in ${home()}, because not all settings can be read: ${e.message}`);
    return;
  }
  const left = clear([...given.map((entry) => inside(entry).command), ...also, ...(state().printed ?? [])]);
  if (left.length) console.log(`\nStill running, so it stays for now: ${left.join(", ")}\nIt goes with the next setup or setup --undo after your agents are closed.`);
}

async function connect(said, put) {
  const wanted = said.names.length ? said.names : Object.keys(AGENTS);
  const here = wanted.filter((name) => agentProgram(name));
  for (const name of said.names) if (!here.includes(name)) throw new Error(`${AGENTS[name].title} isn't installed (no ${name} on PATH)`);
  if (!here.length) throw new Error("neither Claude Code nor Codex is installed (no claude or codex on PATH). Install one, then run this again. For another MCP client, setup --print prints what to put into its settings");

  let changed = 0;
  let refused = 0;
  // An agent that runs now can still start what its entry named.
  const replaced = [];
  for (const name of here) {
    const agent = AGENTS[name];
    const program = agentProgram(name);
    const now = agent.read(program);
    console.log(`\n${agent.title}`);
    if (now && does(now, put)) {
      console.log(`  It has this already: ${says(now)}`);
      if (!said["dry-run"]) copy();
      continue;
    }
    const note = noteOf(name, () => now);
    const mine = state()[note];
    // Without `put` that setup was broken off, and the entry can be there all the same.
    const ours = !!mine && (isDeepStrictEqual(now, mine.put) || (!mine.put && !!now && looksOurs(now)));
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
  ${why === "SESSION" ? TERMINAL("setup") : `It couldn't be put back exactly by --undo (${why}). Remove or rename it in ${agent.file()} yourself, then run this again.`}`);
        refused++;
        continue;
      }
    }
    const lost = ours ? [] : besides(now, put);
    console.log(`  File    ${agent.file()}, for all your projects
  Now     ${now ? `${NAME} starts: ${says(now)}` : `no server called ${NAME}`}${lost.length ? `\n          and sets ${lost.join(", ")}, which the new one doesn't` : ""}
  Then    ${NAME} starts: ${says(put)}
          a copy of this version's engine, with FFmpeg from ${dirname(put.env.TOMADA_FFMPEG)}
  Stays   everything else in it. To take it back: setup --undo, in place of setup`);
    if (said["dry-run"]) continue;
    if (!(await ask(now ? "Replace it?" : "Add it?", said.yes))) {
      refused++;
      continue;
    }
    copy();
    // Before the first change, so that whatever happens then can be undone.
    const before = mine ? (ours || !now ? mine.before : now) : now;
    remember({ ...state(), [note]: { file: agent.file(), put: null, before } });
    if (now) agent.remove(program);
    agent.add(program, put);
    const is = agent.read(program);
    if (!does(is, put)) throw new Error(`${agent.title} doesn't show the new entry. See ${agent.file()}`);
    remember({ ...state(), [note]: { file: agent.file(), put: is, before } });
    changed++;
    replaced.push(inside(now).command);
    console.log("  Done. It counts from the agent's next start.");
  }
  if (said["dry-run"]) return refused ? 1 : 0;
  console.log();
  await ensure({ yes: said.yes });
  // Those of other versions that nothing uses any more.
  clearCopies(replaced);
  notice(process.stdout);
  if (changed) {
    console.log(`\nTry it: open your agent in a folder with a video and say "Use Tomada to cut the first two seconds and show me a frame."`);
  }
  return refused ? 1 : 0;
}

async function undo(said) {
  const all = state();
  const names = (said.names.length ? said.names : Object.keys(AGENTS)).filter((name) => (agentProgram(name) ? all[noteOf(name, () => AGENTS[name].read(agentProgram(name)))] : all[name]));
  // Without a name it is all taken back, also what was printed.
  const printed = !said.names.length && all.printed?.some((command) => existsSync(command));
  if (!names.length && !printed) {
    const others = Object.entries(all).filter(([, note]) => "put" in note).map(([key, { file }]) => file ?? `another settings folder of ${AGENTS[key]?.title ?? key}, or an entry that was changed since`);
    console.log(`There is nothing to undo in these settings.${others.length ? ` There is a note in ${stateFile()} for: ${others.join(", ")}. CLAUDE_CONFIG_DIR or CODEX_HOME names such a folder.` : ""}`);
    if (!said["dry-run"]) clearCopies();
    return 0;
  }
  let refused = 0;
  for (const name of names) {
    const agent = AGENTS[name];
    const program = agentProgram(name);
    if (!program) {
      console.log(`\n${agent.title}\n  Left alone: it isn't on PATH any more, so its settings can't be changed.`);
      refused++;
      continue;
    }
    const note = noteOf(name, () => agent.read(program));
    const { put, before } = all[note];
    const now = agent.read(program);
    console.log(`\n${agent.title}`);
    // A setup that was broken off left either what was there, ours, or nothing.
    const done = isDeepStrictEqual(now, before);
    if (now && !done && !(put ? isDeepStrictEqual(now, put) : looksOurs(now))) {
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
        console.log(`  Nothing was changed. ${why === "SESSION" ? TERMINAL("setup --undo") : `What was there can't be put back: ${why}. It is kept in ${stateFile()}`}`);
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
    const { [note]: _, ...rest } = state();
    // An entry of ours that is back names an engine, which has to stay as long as it does.
    const back = before && looksOurs(before) ? [{ name, file: agent.file() }] : [];
    remember(back.length ? { ...rest, restored: [...(rest.restored ?? []).filter(({ file }) => file !== back[0].file), ...back] } : rest);
    console.log("  Done.");
    if (before && says(before).includes(`${NAME}@`)) console.log("  That entry starts Tomada through npx or bunx, which take programs and settings from the project's folder. setup without --undo changes it.");
  }
  if (printed && !(await unprint(said))) refused++;
  if (!said["dry-run"]) clearCopies();
  return refused ? 1 : 0;
}
