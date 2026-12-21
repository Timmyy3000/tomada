import { asyncCache } from "../asyncCache";

describe("asyncCache priority", () => {
  it("runs low asks after every normal one, and a normal ask moves a waiting low one up", async () => {
    const order: string[] = [];
    const release: (() => void)[] = [];
    const cache = asyncCache(
      (key) =>
        new Promise<string>((resolve) => {
          order.push(key);
          release.push(() => resolve(key));
        }),
      1,
    );
    cache.get("first");
    cache.get("tile-a", true);
    cache.get("tile-b", true);
    cache.get("timeline");
    cache.get("tile-b"); // the timeline asks for tile-b's file too
    const step = async () => {
      await new Promise((r) => setTimeout(r, 0));
      release.shift()?.();
      await new Promise((r) => setTimeout(r, 0));
    };
    for (let i = 0; i < 5; i++) await step();
    expect(order).toEqual(["first", "timeline", "tile-b", "tile-a"]);
  });

  it("keeps a slot free of low work, so a normal ask starts at once", async () => {
    const started: string[] = [];
    const cache = asyncCache(
      (key) =>
        new Promise<string>(() => {
          started.push(key);
        }),
      2,
    );
    cache.get("tile-a", true);
    cache.get("tile-b", true);
    await new Promise((r) => setTimeout(r, 0));
    expect(started).toEqual(["tile-a"]); // tile-b waits: the last slot is kept
    cache.get("timeline");
    await new Promise((r) => setTimeout(r, 0));
    expect(started).toEqual(["tile-a", "timeline"]);
  });
});
