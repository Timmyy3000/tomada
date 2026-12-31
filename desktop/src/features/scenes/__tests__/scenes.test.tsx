import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { sceneId, sceneOf } from "../../../domain/versions";
import { createEditorStore, StoreContext } from "../../../state/store";
import { putSceneFilm, sceneIdOf } from "../../../test/sceneFilm";
import { MediaPanel } from "../../media/MediaPanel";
import { PropertiesPanel } from "../../properties/PropertiesPanel";
import { Timeline } from "../../timeline/Timeline";

const s = (seconds: number) => seconds * 30;

async function setup(change?: Parameters<typeof putSceneFilm>[1]) {
  const client = new FixtureClient();
  const id = putSceneFilm(client, change);
  const store = createEditorStore(client);
  await store.getState().openProject(id);
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
      <PropertiesPanel />
      <MediaPanel />
    </StoreContext.Provider>,
  );
  return { client, id, store, now: () => store.getState(), user: userEvent.setup({ delay: null }) };
}
const block = (n: number) => document.querySelector<HTMLElement>(`[data-clip-id="c-${n}"]`)!;
const clipOf = (st: ReturnType<Awaited<ReturnType<typeof setup>>["now"]>, id: string) => st.project!.sequence.clips.find((c) => c.id === id)!;

describe("a film with scenes", () => {
  it("shows each as a block with its number and name, and its sound by the number", async () => {
    await setup();
    expect(screen.getByRole("button", { name: /^Scene 11, The lighthouse keeper, V1, 9:31 to 10:29/ })).toBe(block(11));
    expect(screen.getByRole("button", { name: /^Sound of scene 11, A1/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Sound of scene 12/ })).toBeNull();
    expect(screen.getByRole("button", { name: "16 scenes" })).toBeInTheDocument();
    // Scenes aren't files.
    expect(within(screen.getByRole("listbox", { name: "All media" })).queryByText(/lighthouse/)).toBeNull();
  });

  it("opens on a double click at the picture under the playhead, and goes back to it, with the film as it was left", async () => {
    const { store, now } = await setup();
    act(() => (now().selectClips(["c-11", "a-11"]), now().setZoom(5), now().seek(s(591))));
    fireEvent.doubleClick(block(11));
    await waitFor(() => expect(sceneOf(now().project!.id)).toBe(sceneIdOf(11)));
    // 9:31 in, so 20 s into it; its own layers on its own clock.
    expect([now().frame, now().zoom, now().project!.sequence.layers!.length, now().project!.sequence.scenes]).toEqual([s(20), 1, 84, undefined]);
    act(() => store.getState().seek(s(30)));
    await userEvent.click(screen.getByRole("button", { name: "Film" }));
    await waitFor(() => expect(sceneOf(now().project!.id)).toBeNull());
    expect([now().frame, now().zoom, now().selectedClipIds]).toEqual([s(601), 5, ["c-11", "a-11"]]);
  });

  it("opens with Enter once it is selected, and Alt+Up goes back", async () => {
    const { now } = await setup();
    act(() => block(4).focus());
    fireEvent.keyDown(block(4), { key: "Enter" });
    expect(now().selectedClipIds).toContain("c-4");
    fireEvent.keyDown(block(4), { key: "Enter" });
    await waitFor(() => expect(sceneOf(now().project!.id)).toBe(sceneIdOf(4)));
    // The playhead wasn't in it: it begins at its start.
    expect(now().frame).toBe(0);
    fireEvent.keyDown(document.body, { key: "ArrowUp", altKey: true });
    await waitFor(() => expect(sceneOf(now().project!.id)).toBeNull());
  });

  it("goes from one scene straight to another by the list", async () => {
    const { now, user } = await setup();
    await act(async () => void (await now().openScene(sceneIdOf(11))));
    await user.click(screen.getByRole("button", { name: "Scene 11, The lighthouse keeper" }));
    expect(screen.getByRole("menuitemradio", { name: /^Scene 11/ })).toHaveAttribute("aria-checked", "true");
    await user.click(screen.getByRole("menuitemradio", { name: "Scene 4, The market opens, at 2:47" }));
    await waitFor(() => expect(sceneOf(now().project!.id)).toBe(sceneIdOf(4)));
    await user.click(screen.getByRole("button", { name: "Scene 4, The market opens" }));
    await user.click(screen.getByRole("menuitem", { name: /The whole film/ }));
    await waitFor(() => expect(sceneOf(now().project!.id)).toBeNull());
  });

  it("keeps an edit and its Undo in the scene they were made in", async () => {
    const { now } = await setup();
    await now().openScene(sceneIdOf(2));
    await act(async () => void (await now().edit({ type: "delete", clipIds: ["p1"] }, "Deleted it", "Delete it")));
    expect([now().canUndo, now().project!.sequence.clips.length]).toEqual([true, 3]);
    await act(async () => void (await now().openScene(null)));
    expect(now().canUndo).toBe(false);
    await act(async () => void (await now().openScene(sceneIdOf(2))));
    await act(async () => void (await now().undo()));
    expect(now().project!.sequence.clips).toHaveLength(4);
  });
});

describe("a scene that the film shows twice", () => {
  const again = ({ film }: { film: { sequence: { clips: { id: string; start: number; duration: number; sourceIn: number; linkId?: string }[] } } }) => {
    const first = film.sequence.clips.find((c) => c.id === "c-2")!;
    film.sequence.clips.push({ ...first, id: "c-2b", linkId: undefined as never, start: s(900), sourceIn: s(10), duration: s(20) });
  };
  it("is entered and left by the place that was opened, and each has a number of its own", async () => {
    const { now } = await setup(again as never);
    expect(screen.getByRole("button", { name: /^Scene 2, The first boats, V1, 0:58/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Scene 17, The first boats, V1, 15:00/ })).toBeInTheDocument();
    act(() => now().seek(s(905)));
    fireEvent.doubleClick(document.querySelector('[data-clip-id="c-2b"]')!);
    await waitFor(() => expect(sceneOf(now().project!.id)).toBe(sceneIdOf(2)));
    expect(now().frame).toBe(s(15));
    expect(screen.getByRole("button", { name: "Scene 17, The first boats" })).toBeInTheDocument();
    await act(async () => void (await now().openScene(null)));
    expect(now().frame).toBe(s(905));
  });
});

describe("the files of a scene", () => {
  it("are its own at first, or all of the film's, and all where nothing is in it yet", async () => {
    const { now, user } = await setup(({ scenes }) => scenes.set(sceneIdOf(12), { ...scenes.get(sceneIdOf(12))!, clips: [], layers: [] }));
    const count = () => document.querySelectorAll("[data-asset-id]").length;
    expect(screen.queryByRole("radiogroup", { name: "Files" })).toBeNull();
    expect(count()).toBe(21);
    await act(async () => void (await now().openScene(sceneIdOf(11))));
    expect(count()).toBe(4);
    await user.click(screen.getByRole("radio", { name: "Whole film" }));
    expect(count()).toBe(21);
    await act(async () => void (await now().openScene(sceneIdOf(12))));
    expect(screen.getByRole("radio", { name: "Whole film" })).toBeChecked();
    await user.click(screen.getByRole("radio", { name: "This scene" }));
    expect(screen.getByText("Nothing is used here yet")).toBeInTheDocument();
  });
});

describe("a scene that is longer or shorter than its place", () => {
  const grown = ({ scenes }: { scenes: Map<string, { clips: { id: string; duration: number }[] }> }) => {
    const seq = scenes.get(sceneIdOf(5))!;
    seq.clips = seq.clips.map((c) => (c.id === "p2" ? { ...c, duration: c.duration + s(6) } : c));
  };
  it("says so quietly, and one press fits it, moves what comes after and tells what stayed", async () => {
    const { now, user } = await setup(grown as never);
    act(() => now().selectClips(["c-5", "a-5"]));
    expect(screen.getByText("The scene runs 77.0 s. The film shows the first 71.0 s.")).toBeInTheDocument();
    const [voice, music] = [clipOf(now(), "v-4").start, clipOf(now(), "m-theme").start];
    await user.click(screen.getByRole("button", { name: "Fit to 77.0 s" }));
    await waitFor(() => expect(clipOf(now(), "c-5").duration).toBe(s(77)));
    expect(clipOf(now(), "c-6").start).toBe(s(299));
    expect([clipOf(now(), "v-4").start, clipOf(now(), "m-theme").start]).toEqual([voice, music]);
    expect(now().toast?.text).toBe("Scene 5 is 77.0 s long in the film now. 2 clips run across it and stayed.");
    expect(screen.queryByRole("button", { name: /^Fit to \d/ })).toBeNull();
    // All of it is one step.
    await act(async () => void (await now().undo()));
    expect([clipOf(now(), "c-5").duration, clipOf(now(), "c-6").start]).toEqual([s(71), s(293)]);
  });

  it("changes nothing, and says why, where something in the way is locked", async () => {
    const { now } = await setup(grown as never);
    await act(async () => void (await now().edit({ type: "track", trackId: "t-A2", patch: { locked: true } }, "Locked A2")));
    await act(async () => void (await now().fitScene("c-5")));
    expect(now().toast?.text).toBe("A2 is locked, so its later clips can’t move along. Unlock it first.");
    expect(clipOf(now(), "c-5").duration).toBe(s(71));
  });
});

describe("a scene that is locked in the film", () => {
  it("says so inside, and nothing in it changes until it is unlocked there", async () => {
    const { now } = await setup();
    await act(async () => void (await now().edit({ type: "track", trackId: "t-V1", patch: { locked: true } }, "Locked V1")));
    await act(async () => void (await now().openScene(sceneIdOf(4))));
    expect(screen.getByRole("button", { name: "Scene 4, The market opens, locked" })).toBeInTheDocument();
    await act(async () => void (await now().edit({ type: "delete", clipIds: ["p1"] }, "Deleted it")));
    expect(now().toast?.text).toBe("Scene 4 can’t change: V1 is locked in the film. Unlock it there first.");
    expect(now().project!.sequence.clips).toHaveLength(4);
  });
});

describe("a new scene", () => {
  it("goes behind the one under the playhead, opens with its name to be typed, and gets its length on the way back", async () => {
    const { now, user } = await setup();
    act(() => now().seek(s(575)));
    await user.click(screen.getByRole("button", { name: "Add track" }));
    await user.click(screen.getByRole("menuitem", { name: /New scene.*after 11/ }));
    const name = await screen.findByRole("textbox", { name: "Name of the scene" });
    await waitFor(() => expect(name).toHaveFocus());
    await user.type(name, "The keeper’s dog{Enter}", { initialSelectionStart: 0, initialSelectionEnd: 99 });
    expect(await screen.findByRole("button", { name: "Scene 12, The keeper’s dog" })).toBeInTheDocument();
    await act(async () => void (await now().edit({ type: "insert", id: "dog", clip: { trackId: "t-v1", assetId: "film-3", still: true, start: 0, sourceIn: 0, duration: s(18) } }, "Added it")));
    await act(async () => void (await now().openScene(null)));
    expect(screen.getByRole("button", { name: /^Scene 12, The keeper’s dog, V1, 10:29 to 10:47/ })).toBeInTheDocument();
    expect(now().project!.sequence.scenes).toHaveLength(17);
    expect(now().toast?.text).toBe("Scene 12 is 18.0 s long in the film now. 2 clips run across it and stayed.");
  });

  it("keeps its place where nothing was put in, or where somebody trimmed it", async () => {
    const { now } = await setup();
    act(() => now().seek(s(575)));
    await act(async () => void (await now().newScene()));
    const id = sceneOf(now().project!.id)!;
    await act(async () => void (await now().openScene(null)));
    const it_ = () => now().project!.sequence.clips.find((c) => c.scene?.id === id)!;
    expect(it_().duration).toBe(s(5));
    await act(async () => void (await now().edit({ type: "trim", clipId: it_().id, edge: "end", delta: -s(2) }, "Trimmed it")));
    const place = it_().duration;
    await act(async () => void (await now().openScene(id)));
    await act(async () => void (await now().edit({ type: "insert", id: "dog", clip: { trackId: "t-v1", assetId: "film-3", still: true, start: 0, sourceIn: 0, duration: s(18) } }, "Added it")));
    await act(async () => void (await now().openScene(null)));
    expect([place, it_().duration]).toEqual([s(3), s(3)]);
    // And says what there is more of it.
    act(() => now().selectClips([it_().id]));
    expect(screen.getByText("The scene runs 18.0 s. The film shows the first 3.0 s.")).toBeInTheDocument();
  });
});

describe("where there are no scenes", () => {
  it("has nothing of them anywhere", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(<StoreContext.Provider value={store}><Timeline /><MediaPanel /></StoreContext.Provider>);
    await userEvent.click(screen.getByRole("button", { name: "Add track" }));
    expect(document.body.textContent).not.toMatch(/scene/i);
    expect(screen.queryByRole("radiogroup", { name: "Files" })).toBeNull();
  });
});

it("a scene's id says which film it is of", async () => {
  const { id, now } = await setup();
  await now().openScene(sceneIdOf(3));
  expect(now().project!.id).toBe(sceneId(id, sceneIdOf(3)));
});
