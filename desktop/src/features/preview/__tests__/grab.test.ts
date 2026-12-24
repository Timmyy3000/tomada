import { describe, expect, it, vi } from "vitest";
import type { SmallWindow } from "../../../adapter/host/smallWindow";
import { grab, placed, type Place } from "../grab";

const at: Place = { x: 1000, y: 600, width: 480, height: 270 };

describe("moving and sizing the floating preview", () => {
  it("moves by as much as the pointer, and sizes in the film's shape with the opposite side still", () => {
    expect(placed(at, "move", -220, -140)).toEqual({ x: 780, y: 460, width: 480, height: 270 });
    expect(placed(at, "w", -160, 5)).toEqual({ x: 840, y: 600, width: 640, height: 360 });
    expect(placed(at, "n", 5, -90)).toEqual({ x: 1000, y: 510, width: 640, height: 360 });
    expect(placed(at, "nw", -16, -90)).toEqual({ x: 840, y: 510, width: 640, height: 360 });
    expect(placed(at, "se", 160, 0)).toEqual({ x: 1000, y: 600, width: 640, height: 360 });
    // Never too small for its controls, whichever way the film stands.
    expect(placed(at, "e", -400, 0)).toMatchObject({ x: 1000, width: 240, height: 135 });
    expect(placed(at, "w", 400, 0, 1.5)).toMatchObject({ x: 1120, width: 360 });
    expect(placed({ ...at, width: 270, height: 480 }, "s", 0, -400)).toMatchObject({ width: 240, height: 427 });
  });

  it("follows the pointer from the press until it is let go, one place at a time, and then no longer", async () => {
    const { small, places, pointer, press } = held();
    const done = grab(small, "move", press);
    await tick();
    pointer("pointermove", 110, 100);
    pointer("pointermove", 150, 130);
    await tick();
    pointer("pointerup", 160, 140);
    await done;
    expect(places.at(-1)).toEqual({ ...at, x: 1060, y: 640 });
    const count = places.length;
    pointer("pointermove", 300, 300);
    await tick();
    expect(places).toHaveLength(count);
  });

  it("lets go of a quick flick where it ended, though the window's place came later than the pointer went", async () => {
    const { small, places, pointer, press, answer } = held(true);
    const done = grab(small, "move", press);
    pointer("pointermove", 140, 100);
    pointer("pointerup", 180, 100);
    answer();
    await done;
    expect(places).toEqual([{ ...at, x: 1080 }]);
  });

  it("does nothing for a click, and can be taken again after one", async () => {
    const { small, places, pointer, press } = held();
    for (let i = 0; i < 2; i++) {
      const done = grab(small, "move", press);
      await tick();
      pointer("pointerup", 100, 100);
      await done;
    }
    expect(places).toEqual([]);
    const done = grab(small, "move", press);
    pointer("pointerup", 90, 100);
    await done;
    expect(places).toEqual([{ ...at, x: 990 }]);
  });
});

const tick = () => new Promise((r) => setTimeout(r, 0));

/** A window pressed at 100, 100; with `slow` it says where it is only when told to. */
function held(slow = false) {
  const places: Place[] = [];
  let answer = () => {};
  const page = document.body.appendChild(document.createElement("iframe")).contentWindow!;
  const small = {
    window: page,
    place: () => (slow ? new Promise<Place>((r) => (answer = () => r(at))) : Promise.resolve(at)),
    setPlace: vi.fn(async (to: Place) => void places.push(to)),
    fullScreen() {},
    close() {},
  } as SmallWindow;
  const pointer = (type: string, screenX: number, screenY: number) => page.dispatchEvent(Object.assign(new Event(type), { pointerId: 1, screenX, screenY }));
  return { small, places, pointer, press: { pointerId: 1, screenX: 100, screenY: 100, currentTarget: page.document.body }, answer: () => answer() };
}
