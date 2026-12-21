import { render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import type { Peaks } from "../../media/peaks";
import { Timeline } from "../Timeline";

/*
 * L19: a 5 ms full-scale pulse in a sound's last bucket drew as silence on a clip at Fit. A clip's box is 2 px
 * narrower than its time (the gap to the next clip), and the waveform was spread over the box at the timeline's own
 * scale, so its last 2 px of time never drew. The waveform's time now spans the box exactly: the pulse reaches the
 * clip's right edge.
 */
let peaks: Peaks | null = null;
vi.mock("../../media/peaks", async (orig) => ({ ...(await orig<object>()), usePeaks: () => peaks }));

const FPS = 30;

describe("waveform tail in the timeline", () => {
  it("full-scale peaks in a clip's last 5 ms reach the clip's right edge", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const clip = store.getState().project!.sequence.clips.find((c) => c.id === "c-interview-a")!;
    // Silent but for the 5 ms before the clip's source end.
    const end = ((clip.sourceIn + clip.duration) / FPS) * 1000;
    peaks = { rate: 1000, peak: Int16Array.from({ length: Math.ceil(end) + 1000 }, (_, i) => (i >= end - 5 && i < end ? 32767 : 0)) };
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    const box = document.querySelector<HTMLElement>(`[data-clip-id="c-interview-a"]`)!;
    const path = box.querySelector("svg[data-wave] path")!.getAttribute("d")!;
    const pts = [...path.matchAll(/[ML](-?[\d.]+) (-?[\d.]+)/g)].map((m) => [Number(m[1]), Number(m[2])] as [number, number]);
    const upper = pts.slice(0, pts.length / 2);
    const mid = (Math.min(...pts.map(([, y]) => y)) + Math.max(...pts.map(([, y]) => y))) / 2;
    const width = parseFloat(box.style.width);
    const [x, y] = upper.at(-1)!;
    expect(x).toBeCloseTo(width, 6);
    expect(y).toBeLessThan(mid); // drawn above the middle: the pulse, not silence
    // Silence before it.
    expect(upper[Math.floor(upper.length / 2)]![1]).toBeCloseTo(mid, 6);
    peaks = null;
  });
});
