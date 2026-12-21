import { describe, expect, it } from "vitest";
import type { Project, Track } from "../../../domain/types";
import { heardTracks } from "../useScheduledAudio";

const track = (id: string, over: Partial<Track> = {}): Track => ({ id, ref: id, role: id.startsWith("A") ? "audio" : "video", initialRole: "audio", hidden: false, muted: false, locked: false, soloed: false, color: null, ...over });
const project = (tracks: Track[]) => ({ id: "p", sequence: { tracks } }) as unknown as Project;

describe("the tracks scheduled preview sound hears", () => {
  it("asks for every track unless this app holds a solo or a hidden track; stored mutes are the engine's", () => {
    expect(heardTracks(project([track("V1"), track("A1"), track("A2")]))).toBeUndefined();
    expect(heardTracks(project([track("A1", { muted: true }), track("A2")]))).toBeUndefined();
    expect(heardTracks(project([track("A1"), track("A2", { soloed: true })]))).toEqual(["A2"]);
    expect(heardTracks(project([track("A1", { hidden: true }), track("A2")]))).toEqual(["A2"]);
    // A soloed track that is muted: nothing is heard, never everything.
    expect(heardTracks(project([track("A1"), track("A2", { soloed: true, muted: true })]))).toEqual([]);
  });
});
