import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";

/**
 * The program that a script of npm's starts (claude.cmd), by its whole path, or the script itself when it leads to none.
 * Windows starts a script only through its command line, which reads signs in the arguments as its own; a program gets
 * them as they are. npm and pnpm write the program into the script, beside the script's own folder (%dp0%).
 */
export function programOf(script: string): string {
  if (!/\.cmd$/i.test(script)) return script;
  try {
    for (const [, name] of readFileSync(script, "utf8").matchAll(/"%(?:~dp0|dp0%)\\?([^"%]+\.exe)"/gi)) {
      const program = join(dirname(script), name!);
      // Its own copy of Node only runs a file, it isn't the program.
      if (!/[\\/]node\.exe$/i.test(program) && existsSync(program)) return program;
    }
  } catch {
    // Not to be read: as it is.
  }
  return script;
}
