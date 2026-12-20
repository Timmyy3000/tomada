import { describe, expect, it } from "vitest";
import { demoProject } from "../../../adapter/fixtures";
import { clipTarget, mentionCandidates } from "../references";

describe("references to a text clip", () => {
  const project = demoProject();
  const title = project.sequence.clips.find((c) => c.id === "c-title")!;

  it("@ finds it by the name Title", () => {
    const found = mentionCandidates(project, "tit").filter((m) => m.kind === "clip");
    expect(found.map((m) => m.name)).toEqual(["Title"]);
  });

  it("the reference sent to the agent is labelled Title", () => {
    expect(clipTarget(project, title)).toMatchObject({ kind: "clip", clipId: "c-title", label: "Title" });
  });
});
