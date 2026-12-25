import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { programOf } from "../shim";

/** The end of a script as npm writes it; what is before it only finds the script's own folder. */
const npm = (rest: string) => `@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n${rest}\r\n`;

describe("the program a script of npm's starts", () => {
  const dir = mkdtempSync(join(tmpdir(), "tomada-shim-"));
  afterEach(() => rmSync(dir, { recursive: true, force: true }));
  const script = (text: string, ...files: string[][]) => {
    for (const f of files) {
      mkdirSync(join(dir, ...f.slice(0, -1)), { recursive: true });
      writeFileSync(join(dir, ...f), "");
    }
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "claude.cmd"), text);
    return join(dir, "claude.cmd");
  };
  // Windows' folders between the names; on another system the whole is one name, which does for the test.
  const inside = "node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe";
  const file = process.platform === "win32" ? inside.split("\\") : [inside];

  it("is the one written in it, by npm or by pnpm", () => {
    expect(programOf(script(npm(`"%dp0%\\${inside}"   %*`), file))).toBe(join(dir, inside));
    expect(programOf(script(`@SETLOCAL\r\n@"%~dp0\\${inside}" %*\r\n`, file))).toBe(join(dir, inside));
  });

  it("is never Node, which an older Claude's script runs its file with", () => {
    const older = npm('IF EXIST "%dp0%\\node.exe" (\r\n  SET "_prog=%dp0%\\node.exe"\r\n)\r\n"%dp0%\\node.exe"  "%dp0%\\node_modules\\@anthropic-ai\\claude-code\\cli.js" %*');
    const at = script(older, ["node.exe"]);
    expect(programOf(at)).toBe(at);
  });

  it("is the script itself when the program isn't there, and any other path as it is", () => {
    const at = script(npm(`"%dp0%\\${inside}"   %*`));
    expect(programOf(at)).toBe(at);
    expect(programOf(join(dir, "missing.cmd"))).toBe(join(dir, "missing.cmd"));
    expect(programOf(join(dir, "claude.exe"))).toBe(join(dir, "claude.exe"));
  });
});
