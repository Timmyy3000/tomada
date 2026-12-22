import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../../properties/PropertiesPanel";
import { EffectsPanel } from "../EffectsPanel";
import { useLayout } from "../../../app/layout/store";

vi.setConfig({ testTimeout: 20_000 });

// The fixture's V1: street.mov 0:00–0:06, then interview-b.mp4 (linked to its sound) from 0:06.
const CUT = { from: "c-street", to: "c-interview" };

async function setup(client = new FixtureClient()) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  act(() => store.getState().setRailTool("effects"));
  render(
    <StoreContext.Provider value={store}>
      <EffectsPanel />
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  return { store, user: userEvent.setup({ delay: null }) };
}
type Store = Awaited<ReturnType<typeof setup>>["store"];
const transitions = (store: Store) => store.getState().project!.sequence.transitions;
const dissolveTile = () => screen.getByRole("button", { name: /^Dissolve/ });

describe("Effects: a dissolve on a cut (17C/D)", () => {
  it("asks for a cut first and lists them all, those on a locked track left out; back returns to the list", async () => {
    const { store, user } = await setup();
    act(() => store.getState().setRailTool("transitions"));
    expect(screen.getByText("Which cut? Choose one here, or press + on it in the timeline.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Dissolve/ })).toBeNull();
    const cuts = () => within(screen.getByRole("list", { name: "Cuts" })).getAllByRole("button").map((b) => b.textContent);
    expect(cuts()).toEqual(["street.mov to interview-b.mp4 0:06", "interview-b.mp4 to beach-01.mov 0:24"]);
    await user.click(screen.getByRole("button", { name: /^street\.mov to/ }));
    expect(store.getState().selectedCut).toEqual(CUT);
    await user.click(dissolveTile());
    await user.click(screen.getByRole("button", { name: "All cuts" }));
    expect(store.getState()).toMatchObject({ selectedCut: null, transitionPreview: null });
    await act(() => store.getState().edit({ type: "addTransition", transition: { id: "tr1", transition: "dissolve", ...CUT, before: 6, after: 6 } }, "x"));
    expect(cuts()[0]).toBe("street.mov to interview-b.mp4 Dissolve, 0:06");
    await user.click(screen.getByRole("button", { name: /^street\.mov to/ }));
    expect(store.getState().selectedTransitionId).toBe("tr1");
    await user.click(screen.getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(transitions(store)).toBeUndefined());
    const p = store.getState().project!;
    act(() => store.setState({ project: { ...p, sequence: { ...p.sequence, tracks: p.sequence.tracks.map((t) => ({ ...t, locked: true })) } } }));
    expect(screen.queryByRole("list", { name: "Cuts" })).toBeNull();
  });

  it("opens Transitions for a picked cut and previews 12 frames, 6 a side; Cancel saves nothing", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectCut(CUT));
    expect(store.getState().railTool).toBe("transitions");
    expect(screen.getByRole("heading", { name: "Cut" })).toBeInTheDocument();
    expect(within(screen.getByRole("list", { name: "Its clips" })).getAllByRole("button").map((b) => b.textContent)).toEqual(["street.movends here", "interview-b.mp4starts here"]);
    await user.click(dissolveTile());
    expect(store.getState().transitionPreview).toEqual({ id: "tr1", transition: "dissolve", ...CUT, before: 6, after: 6 });
    expect(dissolveTile()).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText("Dissolve · 0.4 s")).toBeInTheDocument();
    expect(dissolveTile()).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText("Holds 6 frames at each edge to keep the cut at 0:06.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(store.getState().transitionPreview).toBeNull();
    expect(transitions(store)).toBeUndefined();
    expect(store.getState().canUndo).toBe(false);
  });

  it("drops the dissolve preview when you leave Transitions, as its Apply and Cancel go too (review)", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectCut(CUT));
    await user.click(dissolveTile());
    expect(store.getState().transitionPreview).not.toBeNull();
    act(() => store.getState().setRailTool("effects"));
    expect(store.getState().transitionPreview).toBeNull();
    expect(transitions(store)).toBeUndefined();
  });

  it("drops the dissolve preview when the left column collapses, as Apply and Cancel go off screen (review)", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectCut(CUT));
    await user.click(dissolveTile());
    expect(store.getState().transitionPreview).not.toBeNull();
    try {
      act(() => useLayout.getState().setCollapsed("left", true));
      expect(store.getState().transitionPreview).toBeNull();
      expect(transitions(store)).toBeUndefined();
    } finally {
      act(() => useLayout.getState().reset());
    }
  });

  it("applies to the cut as one edit, selects it, and Properties reads it back", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectCut(CUT));
    await user.click(dissolveTile());
    await user.click(screen.getByRole("button", { name: "Apply to cut" }));
    await waitFor(() => expect(transitions(store)).toEqual([{ id: "tr1", transition: "dissolve", ...CUT, before: 6, after: 6 }]));
    expect(store.getState().selectedTransitionId).toBe("tr1");
    expect(store.getState().toast?.text).toBe("Added a dissolve at 0:06");
    expect(screen.getByRole("heading", { name: "Dissolve" })).toBeInTheDocument();
    expect(screen.getByTestId("transition-length")).toHaveTextContent("0.40 s");
    expect(screen.getByTestId("transition-length")).toHaveAttribute("title", "12 frames");
    for (const side of ["Before cut", "After cut"]) expect(screen.getByText(side).nextElementSibling).toHaveTextContent("0.20 s");
    // Effects stays on the new dissolve, not back at "Point at a cut".
    expect(store.getState().railTool).toBe("transitions");
    expect(screen.getByText("Dissolve is on")).toBeInTheDocument();
    // Its length: the viewer follows the slider, and letting go is one edit, the same on both sides.
    const length = screen.getAllByRole("slider", { name: "Length" })[0]!;
    fireEvent.change(length, { target: { value: "20" } });
    expect(store.getState().transitionPreview).toMatchObject({ id: "tr1", before: 10, after: 10 });
    expect(transitions(store)![0]).toMatchObject({ before: 6, after: 6 });
    fireEvent.pointerUp(length);
    await waitFor(() => expect(transitions(store)![0]).toMatchObject({ before: 10, after: 10 }));
    expect(store.getState().transitionPreview).toBeNull();
    await act(() => store.getState().undo());
    expect(transitions(store)![0]).toMatchObject({ before: 6, after: 6 });
    await act(() => store.getState().undo());
    expect(transitions(store)).toBeUndefined();
    expect(store.getState().selectedTransitionId).toBeNull();
  });

  it("reads uneven sides back (17I: 9 before, 8 after) and deletes from Properties", async () => {
    const { store, user } = await setup();
    await act(() => store.getState().edit({ type: "addTransition", transition: { id: "tr1", transition: "dissolve", ...CUT, before: 9, after: 8 } }, "x"));
    act(() => store.getState().selectTransition("tr1"));
    expect(screen.getByTestId("transition-length")).toHaveAttribute("title", "17 frames");
    expect(screen.getByTestId("transition-length")).toHaveTextContent("0.57 s");
    expect(screen.getByText("Before cut").nextElementSibling).toHaveTextContent("0.30 s");
    expect(screen.getByText("After cut").nextElementSibling).toHaveTextContent("0.27 s");
    await user.click(screen.getByRole("radio", { name: "Cut" }));
    await waitFor(() => expect(transitions(store)).toBeUndefined());
    expect(store.getState().toast?.text).toBe("Deleted the dissolve at 0:06");
    // The cut stays selected, and a dissolve can be put back on it here.
    expect(screen.getByRole("heading", { name: "Cut" })).toBeInTheDocument();
    await user.click(screen.getByRole("radio", { name: "Dissolve" }));
    await waitFor(() => expect(transitions(store)).toMatchObject([{ ...CUT, before: 6, after: 6 }]));
    expect(screen.getByRole("heading", { name: "Dissolve" })).toBeInTheDocument();
  });

  it("says so when an edit separates the clips and takes the dissolve with it", async () => {
    const { store } = await setup();
    await act(() => store.getState().edit({ type: "addTransition", transition: { id: "tr1", transition: "dissolve", ...CUT, before: 6, after: 6 } }, "x"));
    await act(() => store.getState().edit({ type: "move", clipIds: ["c-interview", "c-interview-a"], delta: 10 }, "Moved interview-b.mp4"));
    expect(transitions(store)).toBeUndefined();
    expect(store.getState().toast?.text).toBe("Moved interview-b.mp4. Removed the dissolve on its cut: the clips no longer meet.");
  });

  it("keeps one selection at a time: a clip, a cut or a transition", async () => {
    const { store } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    act(() => store.getState().selectCut(CUT));
    expect(store.getState().selectedClipIds).toEqual([]);
    act(() => store.getState().selectClips(["c-product"]));
    expect(store.getState().selectedCut).toBeNull();
  });

  it("keeps Apply unavailable, with the reason, where transitions can't be saved", async () => {
    const client = new FixtureClient();
    const real = client.unsupported.bind(client);
    vi.spyOn(client, "unsupported").mockImplementation((cap) => (cap === "addTransition" ? "The engine has no transitions yet." : real(cap)));
    const { store, user } = await setup(client);
    act(() => store.getState().selectCut(CUT));
    await user.click(dissolveTile());
    expect(screen.getByRole("button", { name: "Apply to cut" })).toBeDisabled();
    expect(screen.getByRole("radio", { name: "Dissolve" })).toBeDisabled();
    expect(screen.getAllByText("The engine has no transitions yet.")).toHaveLength(2); // in Effects and in Properties
  });

  it("a cut picked while Effects or Motion is open brings Transitions forward; while Media is, it doesn't", async () => {
    const { store } = await setup();
    act(() => store.getState().setRailTool("motion"));
    act(() => store.getState().selectCut(CUT));
    expect(store.getState().railTool).toBe("transitions");
    act(() => store.getState().setRailTool("media"));
    act(() => store.getState().selectCut(CUT));
    expect(store.getState().railTool).toBe("media");
  });

  it("drops an unsaved dissolve and its cut when the rail leaves Effects (review P2)", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectCut(CUT));
    await user.click(dissolveTile());
    expect(store.getState().transitionPreview).not.toBeNull();
    act(() => store.getState().setRailTool("media"));
    expect(store.getState().transitionPreview).toBeNull();
    expect(store.getState().selectedCut).toBeNull();
    expect(transitions(store) ?? []).toEqual([]);
  });

  it("forgets the cut, the dissolve and its preview when a project is opened again (review P2)", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectCut(CUT));
    await user.click(dissolveTile());
    await act(() => store.getState().openProject("p-walkthrough"));
    expect(store.getState().selectedCut).toBeNull();
    expect(store.getState().transitionPreview).toBeNull();
    act(() => store.getState().selectTransition("tr-gone"));
    await act(() => store.getState().openProject("p-walkthrough"));
    expect(store.getState().selectedTransitionId).toBeNull();
  });
});
