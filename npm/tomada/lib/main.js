import { serve } from "./serve.js";
import { VERSION } from "./system.js";

const HELP = `Tomada ${VERSION}: a local video editor that agents can use.

  npx tomada                     The engine as an MCP server, on this folder or the app's project folders.
                                 Everything after it goes to the engine: npx tomada --root <folder>
  npx tomada setup               Connect it to Claude Code or Codex. Shows the change and asks first. After an
                                 update of Tomada, run it again: the agent keeps to the version it was given.
  npx tomada setup claude|codex  Only that one. --root <folder>: always work in that folder.
  npx tomada setup --print       For another MCP client: print the entry for its settings, and change none.
                                 --root <folder> as above.
  npx tomada setup --undo        Take it out again, and put back what was there.
  npx tomada ffmpeg              Look for an FFmpeg that Tomada can use, and offer to download one.
  npx tomada app                 Windows: download, check, install and open the desktop app.
                                 On a Mac it says where to download it.

  Run these in your own folder, not in a project from somebody else: npx takes settings and programs from the
  folder it is started in, before Tomada begins. If you ran setup with 0.7.1 or older, run it again once: your
  agent then starts Tomada without npx.

  --yes answers every question with yes. --dry-run (setup, app) only shows what would happen.`;

export async function main(args) {
  // For whatever is started from here on through Windows' shell, npm's own starters among it: it doesn't look in the
  // current folder for programs then.
  if (process.platform === "win32") process.env.NoDefaultCurrentDirectoryInExePath = "1";
  const [command, ...rest] = args;
  switch (command) {
    case "setup":
      return (await import("./setup.js")).setup(rest);
    case "ffmpeg":
      return (await import("./ffmpeg.js")).command(rest);
    case "app":
      return (await import("./app.js")).app(rest);
    case "help":
    case "--help":
    case "-h":
      console.log(HELP);
      return 0;
    case "--version":
    case "-v":
      console.log(VERSION);
      return 0;
  }
  if (command && !command.startsWith("-")) {
    console.error(`tomada: there is no command "${command}"\n\n${HELP}`);
    return 2;
  }
  return serve(args);
}

/** The words after a command: flags it knows, values, and names. Anything else is a mistake, said at once. */
export function words(args, { flags = [], values = [], names = [] }) {
  const out = { names: [] };
  for (let i = 0; i < args.length; i++) {
    const word = args[i];
    const key = word.replace(/^--/, "");
    if (word.startsWith("--") && flags.includes(key)) out[key] = true;
    else if (word.startsWith("--") && values.includes(key)) {
      if (args[i + 1] === undefined) throw new Error(`${word} needs a value`);
      out[key] = args[++i];
    } else if (names.includes(word)) out.names.push(word);
    else throw new Error(`"${word}" isn't known here. The command "help" lists what is`);
  }
  return out;
}
