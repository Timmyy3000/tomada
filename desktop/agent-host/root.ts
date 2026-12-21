import { readdirSync, realpathSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { isAbsolute, parse, relative } from "node:path";

/**
 * Why `dir` can't be the agent's workspace, or null when it can: it must be a project's folder (holding a .toma), and
 * not a whole drive, the home folder or a folder above it. The app checks the same before starting the host; this is
 * the second check.
 */
export function rootProblem(dir: string, home = homedir()): string | null {
  let real: string;
  try {
    real = realpathSync(dir);
    if (!statSync(real).isDirectory()) return "isn't a folder";
  } catch {
    return "doesn't exist";
  }
  if (parse(real).root === real) return "is a whole drive";
  let realHome = home;
  try {
    realHome = realpathSync(home);
  } catch {
    // No home folder to compare with.
  }
  const up = relative(real, realHome);
  if (up === "" || (!up.startsWith("..") && !isAbsolute(up))) return "is the home folder or holds it";
  if (!readdirSync(real).some((f) => /\.toma$/i.test(f))) return "holds no Tomada project";
  return null;
}
