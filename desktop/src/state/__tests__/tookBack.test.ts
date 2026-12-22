import { expect, it } from "vitest";
import type { Clip, Sequence, Track } from "../../domain/types";
import { tookBack } from "../tookBack";

const clip = (id: string, trackId: string) => ({ id, trackId }) as Clip;
const seq = (clips: Clip[]) => ({ tracks: [{ id: "V1", ref: "V1" }, { id: "A1", ref: "A1" }] as Track[], clips }) as unknown as Sequence;
const sounds = (n: number) => Array.from({ length: n }, (_, i) => clip(`s${i}`, "A1"));

it("says what left when it was the agent's step or a large one, and nothing of a small one of one's own", () => {
  const before = seq([clip("v", "V1"), ...sounds(6)]);
  const agent = { label: "sound", agent: true };
  expect(tookBack(before, { sequence: seq([clip("v", "V1")]), undone: agent })).toBe("Took back \u201csound\u201d: 6 sound clips.");
  expect(tookBack(before, { sequence: seq([]), undone: { agent: false } })).toBe("Took back a step: 1 video clip, 6 sound clips.");
  expect(tookBack(before, { sequence: before, undone: { ...agent, layers: 12 } })).toBe("Took back \u201csound\u201d: 12 texts and graphics.");
  expect(tookBack(before, { sequence: before, undone: agent })).toBe("Took back \u201csound\u201d.");
  expect(tookBack(before, { sequence: seq(sounds(6)), undone: { label: "Add", agent: false } })).toBeNull();
});
