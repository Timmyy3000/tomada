import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { ActionStatus } from "../../../app/ActionStatus";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { putSceneFilm, sceneIdOf } from "../../../test/sceneFilm";
import { Timeline } from "../../timeline/Timeline";
import { FilmSilent, HearFilm, heardHere } from "../HearFilm";

const s = (seconds: number) => seconds * 30;
afterEach(() => localStorage.clear());

/** The made-up film with a client that can play the film in a scene; scene 12 is silent and has the film's voice over it. */
async function setup({ can = true } = {}) {
  const client = new FixtureClient();
  const id = putSceneFilm(client, ({ film }) => {
    // The film shows it from its fourth second on.
    Object.assign(film.sequence.clips.find((c) => c.id === "c-12")!, { sourceIn: s(4), duration: s(20) });
  });
  if (can) Object.assign(client, { previewFilm: vi.fn(() => null) });
  const store = createEditorStore(client);
  await store.getState().openProject(id);
  render(
    <StoreContext.Provider value={store}>
      <ActionStatus />
      <HearFilm />
      <FilmSilent />
      <Timeline />
    </StoreContext.Provider>,
  );
  const enter = (n: number | null) => act(async () => void (await store.getState().openScene(n === null ? null : sceneIdOf(n))));
  return { store, now: () => store.getState(), enter, user: userEvent.setup({ delay: null }) };
}
const button = () => screen.queryByRole("button", { name: "Hear the film", pressed: false }) ?? screen.queryByRole("button", { name: "Hear the film", pressed: true });

it("is off at first, offered once where the scene is silent and somebody speaks, and kept for the film", async () => {
  const { now, enter, user } = await setup();
  expect(button()).toBeNull();
  await enter(12);
  expect(now().hearFilm).toBe(false);
  expect(screen.getByText(/^This scene has no sound of its own\. You can hear the film here/)).toBeInTheDocument();
  await user.click(screen.getByTitle("What the film plays at this place, with the voice and the music"));
  expect([now().hearFilm, now().toast]).toEqual([true, null]);
  expect(heardHere(now())).toEqual({ from: s(4), to: s(24), by: s(629 - 4) });
  // The film's voice is there to look at; none of it is a clip.
  const row = screen.getByRole("img", { name: /^The voice in the film at this place/ });
  expect(row.querySelectorAll("[data-clip-id], button")).toHaveLength(0);
  expect(row.querySelectorAll("span > em, svg, div > span").length).toBeGreaterThan(0);
  // Outside what the film shows it says why nothing is heard.
  act(() => now().seek(s(2)));
  expect(screen.getByText(/^The film doesn’t show this part of the scene/)).toBeInTheDocument();
  // Its row stays all the same: the rows below don't jump as the playhead goes.
  expect(screen.getByRole("img", { name: /^The voice in the film at this place/ })).toBe(row);
  act(() => now().seek(s(5)));
  expect(screen.queryByText(/^The film doesn’t show this part/)).toBeNull();
  await enter(null);
  expect([heardHere(now()), button()]).toEqual([null, null]);
  await enter(11);
  expect(now().hearFilm).toBe(true);
  await user.click(button()!);
  expect([now().hearFilm, screen.queryByRole("img", { name: /^The voice in the film/ })]).toEqual([false, null]);
  await enter(null);
  await enter(12);
  expect(now().toast?.offer).toBeUndefined();
});

it("takes the offer away as soon as it is on, also by the switch", async () => {
  const { now, enter, user } = await setup();
  await enter(12);
  expect(now().toast?.offer).toBe("hearFilm");
  await user.click(screen.getByTitle(/^Hear the film: what it plays/));
  expect([now().hearFilm, now().toast]).toEqual([true, null]);
});

it("isn't offered where the scene has a sound", async () => {
  const one = await setup();
  await one.enter(11);
  expect([one.now().toast, button() !== null]).toEqual([null, true]);
});
it("isn't there with a client that can't", async () => {
  const { now, enter } = await setup({ can: false });
  await enter(12);
  expect([now().toast, button()]).toEqual([null, null]);
});
