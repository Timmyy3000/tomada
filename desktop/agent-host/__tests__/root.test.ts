import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, parse } from "node:path";
import { afterAll, describe, expect, it } from "vitest";
import { rootProblem } from "../root";

const dir = mkdtempSync(join(tmpdir(), "tomada-root-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

describe("the agent host's own check of its workspace", () => {
  it("takes only a project's folder: not a drive, the home folder or above it, or a folder with no project", () => {
    const project = join(dir, "intro");
    mkdirSync(join(project, "me"), { recursive: true });
    writeFileSync(join(project, "cut.toma"), "{}");
    expect(rootProblem(project, join(dir, "elsewhere"))).toBeNull();
    expect(rootProblem(project, project)).toBe("is the home folder or holds it");
    expect(rootProblem(project, join(project, "me"))).toBe("is the home folder or holds it");
    expect(rootProblem(join(project, "me"), join(dir, "elsewhere"))).toBe("holds no Tomada project");
    expect(rootProblem(join(dir, "missing"))).toBe("doesn't exist");
    expect(rootProblem(join(project, "cut.toma"))).toBe("isn't a folder");
    expect(rootProblem(parse(dir).root)).toBe("is a whole drive");
  });
});
