import { act, render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { conformanceProject, FPS } from "../../../conformance/fixture";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../Timeline";

/** Waveform renders: each one reads its peaks, so a render on a tick (and a path rebuilt with it) counts here. */
const renders = vi.hoisted(() => ({ n: 0, body: 0 }));
// The ruler's labels are formatted only when the timeline body renders: they count its renders.
vi.mock("../../../domain/time", async (orig) => {
  const real = await orig<typeof import("../../../domain/time")>();
  return {
    ...real,
    formatRuler: (...args: Parameters<typeof real.formatRuler>) => {
      renders.body++;
      return real.formatRuler(...args);
    },
  };
});
vi.mock("../../media/peaks", async (orig) => {
  const { fakePeaks } = await import("../../../test/fakePeaks");
  return {
    ...(await orig<object>()),
    usePeaks: () => {
      renders.n++;
      return fakePeaks;
    },
  };
});

/*
 * Playback moves the playhead every frame. The waveforms don't change with it: a frame tick must not re-subscribe
 * their scroll listener and ResizeObserver or rebuild their paths (20ebb13 review P2). 20 sound clips, 300 ticks.
 */
let observers = 0;
let scrollSubs = 0;
class CountingObserver {
  constructor() {
    observers++;
  }
  observe() {}
  disconnect() {}
  unobserve() {}
}
const realAdd = EventTarget.prototype.addEventListener;
afterEach(() => {
  EventTarget.prototype.addEventListener = realAdd;
  vi.unstubAllGlobals();
});

describe("waveforms during playback", () => {
  it("a playhead tick re-subscribes nothing and renders only the playhead, not the timeline or its waveforms", { timeout: 30_000 }, () => {
    vi.stubGlobal("ResizeObserver", CountingObserver);
    EventTarget.prototype.addEventListener = function (this: EventTarget, type: string, ...rest: unknown[]) {
      if (type === "scroll") scrollSubs++;
      return realAdd.call(this, type, ...(rest as [EventListener]));
    };
    const project = conformanceProject();
    const { linkId: _unlinked, ...sound } = project.sequence.clips.find((c) => c.trackId === "t-a1")!;
    // 20 sound clips across the timeline.
    project.sequence.clips = [
      ...project.sequence.clips.filter((c) => !c.trackId.startsWith("t-a")),
      ...Array.from({ length: 20 }, (_, i) => ({ ...sound, id: `s${i}`, start: i * FPS, duration: FPS - 2 })),
    ];
    const store = createEditorStore(new FixtureClient(), { project, frame: 0 });
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    expect(document.querySelectorAll("svg[data-wave]").length).toBe(20);
    const [o0, s0] = [observers, scrollSubs];
    const paths = [...document.querySelectorAll("svg[data-wave] path")].map((el) => [el, el.getAttribute("d")]);
    const [r0, b0] = [renders.n, renders.body];
    const playhead = () => document.querySelector<HTMLElement>("[data-playhead-line]")!.style.transform;
    const at0 = playhead();
    const t0 = performance.now();
    for (let f = 1; f <= 300; f++) act(() => store.setState({ frame: f }));
    const ms = performance.now() - t0;
    console.log(`300 ticks, 20 sound clips: ${ms.toFixed(0)} ms (${(ms / 300).toFixed(2)} ms a tick), ${observers - o0} observers and ${scrollSubs - s0} scroll listeners made`);
    expect(observers - o0).toBe(0);
    expect(scrollSubs - s0).toBe(0);
    expect(renders.n - r0).toBe(0);
    // The timeline itself renders only when what the playhead allows changes (it enters or leaves a clip), never per
    // tick: at most twice for each of the 20 clips it crosses, against 300 ticks.
    const labels = document.querySelectorAll('[class*="tickLabel"]').length;
    expect((renders.body - b0) / labels).toBeLessThanOrEqual(40);
    expect(playhead()).not.toBe(at0);
    expect([...document.querySelectorAll("svg[data-wave] path")].map((el) => [el, el.getAttribute("d")])).toEqual(paths);
  });
});
