import { afterEach, describe, expect, it, vi } from "vitest";
import type { Sequence } from "../../../domain/types";
import { changedIn, glow } from "../changed";

const seq = (clips: object[], layers: object[] = []) => ({ clips, layers }) as unknown as Sequence;

describe("what the agent changed", () => {
  it("is what is new or not as it was, not what only came back in a new object", () => {
    const was = seq([{ id: "a", start: 0 }, { id: "b", start: 5 }, { id: "gone" }], [{ id: "word", color: "#fff" }]);
    const now = seq([{ id: "a", start: 0 }, { id: "b", start: 9 }, { id: "new" }], [{ id: "word", color: "#ff0" }]);
    expect([...changedIn(was, now)]).toEqual(["b", "new", "word"]);
  });

  describe("on the timeline", () => {
    afterEach(() => {
      vi.useRealTimers();
      document.body.innerHTML = "";
    });
    const box = (left: number) => () => ({ left, right: left + 50, top: 10, bottom: 40, width: 50, height: 30 }) as DOMRect;
    const shown = () => document.querySelector("[data-agent-glow]");
    const timeline = () => {
      document.body.innerHTML = `<div data-timeline-scroller><i data-clip-id="a"></i><i data-layers="word other"></i><i data-clip-id="far"></i></div>`;
      const [scroller, ...things] = [document.querySelector("[data-timeline-scroller]")!, ...document.querySelectorAll("i")];
      scroller!.getBoundingClientRect = () => ({ left: 0, right: 500, top: 0, bottom: 300, width: 500, height: 300 }) as DOMRect;
      [10, 80, 900].forEach((x, i) => (things[i]!.getBoundingClientRect = box(x)));
    };

    it("marks only what is in sight, leaves the timeline as it is, and goes by itself", () => {
      vi.useFakeTimers();
      timeline();
      const before = document.querySelector("[data-timeline-scroller]")!.innerHTML;
      glow(new Set(["a", "word", "far"]));
      expect(shown()!.childElementCount).toBe(2);
      expect(document.querySelector("[data-timeline-scroller]")!.innerHTML).toBe(before);
      vi.advanceTimersByTime(900);
      expect(shown()).toBeNull();
    });

    it("ends at once when the person does something", () => {
      for (const what of ["pointerdown", "wheel", "keydown"]) {
        timeline();
        glow(new Set(["a"]));
        expect(shown()).not.toBeNull();
        window.dispatchEvent(new Event(what));
        expect(shown()).toBeNull();
      }
    });
  });
});
