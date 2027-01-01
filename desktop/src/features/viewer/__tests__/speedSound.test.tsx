import { render, renderHook, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { StoreApi } from "zustand";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { applyEdit } from "../../../domain/edits";
import type { Project } from "../../../domain/types";
import { createEditorStore, StoreContext, type EditorStore } from "../../../state/store";
import { useScheduledRoute } from "../useScheduledAudio";
import { Viewer } from "../Viewer";

const mixer = vi.hoisted(() => ({ rate: 44100 }));
vi.mock("../mixer", async (orig) => ({
  ...(await orig<object>()),
  scheduledRoute: (rate: number) => (rate === mixer.rate ? {} : null),
  reopenAt: vi.fn((rate: number) => void (mixer.rate = rate)),
}));

async function open() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const project = store.getState().project!;
  const half = (id = "c-interview"): Project => ({ ...project, sequence: applyEdit(project.sequence, { type: "speed", clipId: id, duration: project.sequence.clips.find((c) => c.id === id)!.duration * 2, backwards: false, push: true }, () => 1e6) });
  return { store, project, half };
}
const asking = (over: object | null) => ({ getState: () => ({ client: { previewAudio: () => over } }) }) as unknown as StoreApi<EditorStore>;
const engine = { pin: { rate: 48000 } };

beforeEach(() => void (mixer.rate = 44100));

describe("the sound of a clip at another speed", () => {
  it("is the engine's too in a scene where the film can be heard, before it is: nothing changes over at the switch", async () => {
    const { project } = await open();
    mixer.rate = 48000;
    const { result, rerender } = renderHook(({ can }) => useScheduledRoute(asking(engine), project, false, false, can), { initialProps: { can: false } });
    expect(result.current).toBe(false);
    rerender({ can: true });
    expect(result.current).toBe(true);
  });

  it("is the engine's, whatever the switch says, at the film's own rate", async () => {
    const { project, half } = await open();
    const { result, rerender } = renderHook(({ p, source }) => useScheduledRoute(asking(engine), p, source, false), { initialProps: { p: project, source: false } });
    // A film without: as the switch says, which is off.
    expect([result.current, mixer.rate]).toEqual([false, 44100]);
    rerender({ p: half(), source: false });
    expect(mixer.rate).toBe(48000);
    rerender({ p: half(), source: false });
    expect(result.current).toBe(true);
    rerender({ p: half(), source: true });
    expect(result.current).toBe(false);
  });

  it("isn't asked for when nobody hears it", async () => {
    const { half } = await open();
    const p = half();
    const muted = { ...p, sequence: { ...p.sequence, tracks: p.sequence.tracks.map((t) => (t.id === p.sequence.clips.find((c) => c.id === "c-interview-a")!.trackId ? { ...t, muted: true } : t)) } };
    expect(renderHook(() => useScheduledRoute(asking(engine), muted, false, false)).result.current).toBe(false);
    expect(mixer.rate).toBe(44100);
  });

  it("stays the engine's while it plays when that clip is muted, and is decided anew after", async () => {
    const { half } = await open();
    const p = half();
    const muted = { ...p, sequence: { ...p.sequence, tracks: p.sequence.tracks.map((t) => (t.id === p.sequence.clips.find((c) => c.id === "c-interview-a")!.trackId ? { ...t, muted: true } : t)) } };
    mixer.rate = 48000;
    const { result, rerender } = renderHook(({ q, playing }) => useScheduledRoute(asking(engine), q, false, playing), { initialProps: { q: p, playing: true } });
    const seen = [result.current];
    for (const [q, playing] of [[muted, true], [p, true], [muted, true], [muted, false], [muted, true]] as const) {
      rerender({ q, playing });
      seen.push(result.current);
    }
    expect(seen).toEqual([true, true, true, true, false, false]);
  });

  it("is said to be missing where the engine's can't be had", async () => {
    const { store, project, half } = await open();
    const at = project.sequence.clips.find((c) => c.id === "c-interview")!.start + 5;
    store.setState({ project: half(), frame: at });
    render(
      <StoreContext.Provider value={store}>
        <Viewer />
      </StoreContext.Provider>,
    );
    expect(screen.getByText(/^The sound of a clip can’t be played here/)).toBeInTheDocument();
  });
});
