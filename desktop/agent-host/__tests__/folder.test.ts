import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { beforeEach, describe, expect, it } from "vitest";
import { folderSettings } from "../folder";

let home: string, film: string;
const put = (file: string, text = "x", from = film) => {
  mkdirSync(dirname(join(from, file)), { recursive: true });
  writeFileSync(join(from, file), text);
};
const now = () => folderSettings(film, home);

beforeEach(() => {
  home = mkdtempSync(join(tmpdir(), "folder-"));
  film = join(home, "Films", "sea");
  mkdirSync(film, { recursive: true });
});

describe("what a project's folder brings for the agent", () => {
  it("is nothing in a folder with a film, nor what the person has in their own", () => {
    put("film.toma");
    put(".claude/settings.json", "{}", home);
    put("CLAUDE.md", "mine", home);
    expect(now()).toBeNull();
  });

  it("names it, in the folders above too", () => {
    put(".claude/settings.json", "{}");
    put(".mcp.json");
    put("AGENTS.md", "x", dirname(film));
    put(".codex/config.toml", "x", dirname(film));
    expect(now()).toMatchObject({ starts: true, files: [".claude/", ".mcp.json", "../.codex/", "../AGENTS.md"] });
  });

  it("is the same whatever is written in the words, and another once something can start a program", () => {
    put("CLAUDE.md");
    put(".claude/rules/style.md");
    const words = now();
    expect(words).toMatchObject({ mark: "words", starts: false, files: [".claude/", "CLAUDE.md"] });
    put("CLAUDE.md", "other");
    put("AGENTS.md", "new");
    put(".claude/CLAUDE.md", "new");
    put(".claude/scheduled_tasks.lock", "1");
    expect(now()!.mark).toBe("words");
    const marks = new Set(["words"]);
    for (const [file, text] of [[".mcp.json", "a"], [".mcp.json", "b"], [".claude/settings.local.json", "{}"], [".claude/skills/x/SKILL.md", "a"], [".claude/agents/a.md", "a"], [".codex/hooks.json", "a"], [".agents/skills/y/run.sh", "a"]] as const) {
      put(file, text);
      marks.add(now()!.mark);
    }
    expect(marks.size).toBe(8);
    const all = now()!.mark;
    put("AGENTS.md", "newer still");
    expect(now()!.mark).toBe(all);
    rmSync(join(film, ".mcp.json"));
    expect(now()!.mark).not.toBe(all);
  });
});
