import { describe, expect, it, vi } from "vitest";
import { EngineClient } from "../engineClient";
import { FakeTransport } from "./fakeTransport";

describe("the speed of a clip, and groups with clips", () => {
  it("aren't offered with an engine of 0.50.0, which went out without them, though it keeps links", () => {
    const client = new EngineClient(new FakeTransport(), "/ws");
    const engine = vi.spyOn(client, "serverInfo", "get");
    const offered = (contract: string) => {
      engine.mockReturnValue({ name: "tomada", version: "0", contract });
      return (["speed", "hold", "group", "moveGroup", "link", "captionLook", "heldKeys"] as const).filter((c) => client.unsupported(c) === null);
    };
    expect(offered("0.49.0")).toEqual([]);
    expect(offered("0.50.0")).toEqual(["link", "captionLook"]);
    expect(offered("0.51.0")).toEqual(["speed", "hold", "link", "captionLook"]);
    expect(offered("0.52.0")).toEqual(["speed", "hold", "group", "moveGroup", "link", "captionLook"]);
    // A key that holds, to choose by hand.
    expect(offered("0.55.0")).not.toContain("heldKeys");
    expect(offered("0.56.0")).toContain("heldKeys");
  });
});
