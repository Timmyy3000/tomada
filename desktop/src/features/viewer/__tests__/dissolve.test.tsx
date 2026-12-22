import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { dissolveAt } from "../../../domain/transitions";
import type { Transition } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { picturesAt, withDissolve } from "../playback";
import { EffectsPanel } from "../../effects/EffectsPanel";
import { Viewer } from "../Viewer";

// p-walkthrough V1: street 0–180, interview 180–720, the cut at 0:06 (30 fps).
const DISSOLVE: Transition = { id: "tr1", transition: "dissolve", from: "c-street", to: "c-interview", before: 6, after: 6 };

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  return store;
}
const layer = (id: string) => document.querySelector<HTMLVideoElement>(`[data-layer="${id}"]`);

describe("dissolve in the viewer (17C/D)", () => {
  it("weights `to` over the span, as the contract's w = (t − (cut − before)) / (before + after)", async () => {
    const store = await setup();
    const seq = { ...store.getState().project!.sequence, transitions: [DISSOLVE] };
    expect(dissolveAt(seq, 173)).toBeNull();
    expect(dissolveAt(seq, 174)).toEqual({ from: "c-street", to: "c-interview", w: 0 });
    expect(dissolveAt(seq, 180)?.w).toBe(0.5);
    expect(dissolveAt(seq, 185)?.w).toBeCloseTo(11 / 12);
    expect(dissolveAt(seq, 186)).toBeNull();
    // A preview stands in for its cut's own.
    expect(dissolveAt(seq, 186, { ...DISSOLVE, after: 9 })?.w).toBe(12 / 15);
  });

  it("puts the other clip beside the one showing, each running on in its own source", async () => {
    const store = await setup();
    const { sequence: seq, media } = store.getState().project!;
    const before = withDissolve(picturesAt(seq, media, 177), seq, media, 177, { from: "c-street", to: "c-interview", w: 0.25 });
    expect(before.map((l) => l.clip.id)).toEqual(["c-street", "c-interview"]);
    const interview = seq.clips.find((c) => c.id === "c-interview")!;
    expect(before[1]!.time).toBeCloseTo(Math.max(0, (interview.sourceIn - 3) / 30));
    const after = withDissolve(picturesAt(seq, media, 182), seq, media, 182, { from: "c-street", to: "c-interview", w: 0.67 });
    expect(after.map((l) => l.clip.id)).toEqual(["c-street", "c-interview"]);
  });

  it("comes back to the timeline from a source file when Dissolve is picked (review P2)", async () => {
    const store = await setup();
    render(
      <StoreContext.Provider value={store}>
        <EffectsPanel />
      </StoreContext.Provider>,
    );
    act(() => store.getState().previewSource("m-beach"));
    expect(store.getState().playTarget).toBe("source");
    act(() => store.getState().setRailTool("transitions"));
    act(() => store.getState().selectCut({ from: "c-street", to: "c-interview" }));
    await userEvent.setup({ delay: null }).click(screen.getByRole("button", { name: /^Dissolve/ }));
    expect(store.getState().playTarget).toBe("timeline");
    expect(store.getState().frame).toBe(180);
    expect(screen.getByText("Preview · Dissolve")).toBeInTheDocument();
    expect(layer("c-interview")).toHaveStyle({ opacity: "0.5" });
  });

  it("previews a picked dissolve: blended picture, its tag and Play preview", async () => {
    const store = await setup();
    act(() => store.getState().selectCut({ from: "c-street", to: "c-interview" }));
    act(() => store.getState().setTransitionPreview(DISSOLVE));
    act(() => store.getState().seek(180));
    expect(screen.getByText("Preview · Dissolve")).toBeInTheDocument();
    expect(layer("c-street")).toHaveStyle({ opacity: "1" });
    expect(layer("c-interview")).toHaveStyle({ opacity: "0.5" });
    // The clock would move the frame on in jsdom: catch the play request instead.
    const setPlaying = vi.fn();
    store.setState({ setPlaying });
    await userEvent.setup({ delay: null }).click(screen.getByRole("button", { name: "Play preview" }));
    expect(store.getState().frame).toBe(174 - 30);
    expect(setPlaying).toHaveBeenCalledWith(true);
    act(() => store.getState().setTransitionPreview(null));
    expect(screen.queryByText(/^Preview · /)).toBeNull();
    expect(screen.queryByRole("button", { name: "Play preview" })).toBeNull();
  });

  it("Play preview stops where the dissolve ends", async () => {
    const store = await setup();
    act(() => store.getState().selectCut({ from: "c-street", to: "c-interview" }));
    act(() => store.getState().setTransitionPreview(DISSOLVE));
    await userEvent.setup({ delay: null }).click(screen.getByRole("button", { name: "Play preview" }));
    expect(store.getState().playing).toBe(true);
    act(() => store.setState({ frame: 186 }));
    expect(store.getState().playing).toBe(false);
    expect(store.getState().frame).toBe(186);
    // An ordinary play afterwards runs on past it.
    act(() => store.getState().setPlaying(true));
    act(() => store.setState({ frame: 190 }));
    expect(store.getState().playing).toBe(true);
    act(() => store.getState().setPlaying(false));
  });

  it("shows nothing extra away from a dissolve", async () => {
    const store = await setup();
    act(() => store.getState().seek(180));
    expect(layer("c-street")).toBeNull();
    expect(layer("c-interview")).toHaveStyle({ opacity: "1" });
  });
});
