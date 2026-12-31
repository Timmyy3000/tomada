import { expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { MediaAsset, Project } from "../../domain/types";
import { createEditorStore } from "../store";

const kept = (client: FixtureClient) => (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;

it("does a change to a text again on top of an agent's that came first", async () => {
  const client = new FixtureClient();
  kept(client).sequence.layers = [{ id: "title-1", kind: "text", words: "Hi", start: 0, end: 90, x: 10, y: 20, opacity: 100 }];
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  const real = client.applyEdit.bind(client);
  const tries = vi.fn(async (...a: Parameters<typeof real>) => {
    if (tries.mock.calls.length > 1) return real(...a);
    // The agent has moved it, which this app hasn't heard of.
    kept(client).sequence.layers![0]!.x = 500;
    throw Object.assign(new Error("the head is another"), { code: "stale_revision", headRevision: 2 });
  });
  client.applyEdit = tries;
  expect(await store.getState().tryEdit({ type: "layers", ids: ["title-1"], act: { do: "move", dx: 5, dy: 0 } }, "Moved")).toBeNull();
  expect(tries).toHaveBeenCalledTimes(2);
  expect(store.getState().project!.sequence.layers![0]!.x).toBe(505);
});

it("never does it in another film that took the file's place", async () => {
  const client = new FixtureClient();
  kept(client).sequence.layers = [{ id: "title-1", kind: "text", words: "Hi", start: 0, end: 90, x: 10, y: 20, opacity: 100 }];
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  const tries = vi.fn(async () => {
    kept(client).sequence.layers![0]!.x = 500;
    // The engine knows no head to plan the next one against: see watch.rs, same_film.
    throw Object.assign(new Error("another film"), { code: "stale_revision" });
  });
  client.applyEdit = tries;
  expect(await store.getState().tryEdit({ type: "layers", ids: ["title-1"], act: { do: "move", dx: 5, dy: 0 } }, "Moved")).toMatch(/wasn’t applied/);
  expect(tries).toHaveBeenCalledTimes(1);
  expect(store.getState().project!.sequence.layers![0]!.x).toBe(500);
});

it("lets nothing that was begun in the last film end in the one that took its place", async () => {
  const client = new FixtureClient();
  let films = 0;
  Object.assign(client, { filmsAt: () => films, changedElsewhere: async () => films > 0 });
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  store.setState({ frame: 40, zoom: 3 });
  const made = vi.spyOn(client, "applyEdit");
  let typed: string | null = "Half a w";
  store.getState().holdDraft(async () => {}, () => typed, () => void (typed = null));
  // It is read; what is pressed meanwhile waits behind that, and was meant for the film on screen.
  films = 1;
  const synced = store.getState().syncExternal();
  const waits = [
    store.getState().tryEdit({ type: "delete", clipIds: ["c-street"] }, "Deleted"),
    store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted"),
    store.getState().insertAtPlayhead(store.getState().project!.media[0]!.id),
  ];
  expect(await synced).toBe(true);
  expect(await Promise.all(waits)).toEqual([expect.stringMatching(/wasn’t made/), false, false]);
  expect(made).not.toHaveBeenCalled();
  expect(typed).toBeNull();
  // What was lost first, and short: a narrow window cuts it off after two lines. All of it is under Details.
  const { text, detail } = store.getState().toast!;
  expect(text).toBe("What you were typing and your last change weren’t saved: this is another film now.");
  expect(text.length).toBeLessThan(90);
  expect(detail).toBe("Another film was put in the last one’s place.\nYou were typing: Half a w");
  // And another right after that: what was lost is still said.
  films = 2;
  expect(await store.getState().syncExternal()).toBe(true);
  expect(store.getState().toast).toMatchObject({ text, detail });
  // One stays where one was in it, and goes on editing.
  expect([store.getState().frame, store.getState().zoom, store.getState().landed]).toEqual([40, 3, null]);
  expect(await store.getState().tryEdit({ type: "delete", clipIds: ["c-street"] }, "Deleted")).toBeNull();
});

it("stays on Home when the person goes there while another film is read", async () => {
  const client = new FixtureClient();
  let films = 0;
  Object.assign(client, { filmsAt: () => films, changedElsewhere: async () => films > 0 });
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  films = 1;
  const synced = store.getState().syncExternal();
  store.getState().goHome();
  expect(await synced).toBe(false);
  expect(store.getState().screen).toBe("home");
  expect(store.getState().toast).toBeNull();
});

it("doesn't do a change to a text again when the newest state is another film's", async () => {
  const client = new FixtureClient();
  let films = 0;
  Object.assign(client, { filmsAt: () => films });
  kept(client).sequence.layers = [{ id: "title-1", kind: "text", words: "Hi", start: 0, end: 90, x: 10, y: 20, opacity: 100 }];
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  const tries = vi.fn(async () => {
    films = 1;
    throw Object.assign(new Error("the head is another"), { code: "stale_revision", headRevision: 9 });
  });
  client.applyEdit = tries;
  await store.getState().tryEdit({ type: "layers", ids: ["title-1"], act: { do: "move", dx: 5, dy: 0 } }, "Moved");
  expect(tries).toHaveBeenCalledTimes(1);
});

it("keeps what was found of the media though some of it changed meanwhile", async () => {
  const client = new FixtureClient();
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  const [a, b] = store.getState().project!.media as [MediaAsset, MediaAsset];
  let answer = (_: MediaAsset[]) => {};
  Object.assign(client, { lookAgain: () => new Promise<MediaAsset[]>((f) => (answer = f)) });
  const looking = store.getState().lookAgain();
  // One is relinked while the disk is still asked.
  store.setState((s) => ({ project: { ...s.project!, media: s.project!.media.map((m) => (m.id === b.id ? { ...m, name: "relinked.mp4" } : m)) } }));
  answer([{ ...a, status: "missing" }, { ...b, status: "missing" }]);
  await looking;
  const now = store.getState().project!.media;
  expect(now.find((m) => m.id === a.id)!.status).toBe("missing");
  expect(now.find((m) => m.id === b.id)).toMatchObject({ name: "relinked.mp4", status: b.status });
});

it("gives the engine's own words where a save that was cut off left its journal beside a film", async () => {
  const client = new FixtureClient();
  const store = createEditorStore(client);
  const says = async (message: string) => {
    client.openProject = async () => {
      throw Object.assign(new Error(message), { code: "corrupt" });
    };
    await store.getState().openProject("films/a.toma");
    return store.getState().homeError;
  };
  expect(await says("not a .toma project file")).toBe("Tomada can’t read a.toma. It isn’t a Tomada project, or it’s damaged.");
  const why = "a.toma is not whole, neither as it is nor with a.toma-journal, which a save that was cut off left beside it.";
  expect(await says(why)).toBe(why);
});
