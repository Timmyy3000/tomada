import { beforeEach, expect, it, vi } from "vitest";
import type { ProviderEvent } from "../../../agent-host/events";
import { FixtureClient } from "../../adapter/fixtureClient";
import { versionId } from "../../domain/versions";
import { watchFilm } from "../../features/preview/watch";
import { createEditorStore } from "../store";

// jsdom has no small window.
vi.mock("../../features/preview/store", async (real) => ({ ...(await real<object>()), openPreview: async () => {}, usePreview: { getState: () => ({ small: {} }) } }));

const FILM = "p-walkthrough";
const opened = async () => {
  const client = new FixtureClient();
  const store = createEditorStore(client);
  await store.getState().openProject(FILM);
  const s = () => store.getState();
  const clips = (id = s().project!.id) => (client as unknown as { projects: Map<string, { sequence: { clips: { id: string }[] } }> }).projects.get(id)!.sequence.clips.map((c) => c.id);
  const drop = (clip: string) => s().edit({ type: "delete", clipIds: [clip] }, `Deleted ${clip}`, `Delete ${clip}`);
  return { client, store, s, clips, drop };
};
const SHORT = versionId(FILM, "short");
beforeEach(() => localStorage.clear());

it("keeps an edit, its Undo and its History in the version it was made in", async () => {
  const { client, s, clips, drop } = await opened();
  await drop("c-beach");
  expect(await s().newVersion("Short")).toBeNull();
  expect(s().project!.id).toBe(SHORT);
  expect(s().versions.map((v) => v.title)).toEqual(["Main version", "Short"]);
  // It begins as the other is, and nothing from before it can be undone in it.
  expect(clips(SHORT)).toEqual(clips(FILM));
  expect([s().canUndo, await s().undo()]).toEqual([false, false]);

  const main = clips(FILM);
  await drop("c-street");
  expect(clips(SHORT)).not.toContain("c-street");
  expect(clips(FILM)).toEqual(main);

  await s().openVersion("main");
  expect(s().project!.id).toBe(FILM);
  expect(clips()).toContain("c-street");
  // Main's own last edit, not the newest of all.
  await s().undo();
  expect(clips(FILM)).toContain("c-beach");
  expect(clips(SHORT)).not.toContain("c-beach");
  expect((await client.historyPage(SHORT)).rows.map((r) => r.label)).toContain("Delete c-street");
  expect((await client.historyPage(FILM)).rows.map((r) => r.label)).not.toContain("Delete c-street");
});

it("saves what is under way before it switches, and makes nothing in the other version that was asked for in this one", async () => {
  const { client, s, clips, drop } = await opened();
  await s().newVersion("Short");
  await s().openVersion("main");
  // A slow edit, and a value still in its field.
  const apply = client.applyEdit.bind(client);
  const landed: string[] = [];
  client.applyEdit = async (id, ...rest) => {
    await new Promise((r) => setTimeout(r, 20));
    landed.push(id);
    return apply(id, ...rest);
  };
  const free = s().holdDraft(async () => void (await drop("c-beach")), () => null);
  const slow = drop("c-street");
  const switching = s().openVersion("short");
  await slow;
  // Asked for while the other version is on its way in: for the one still on screen, so for neither.
  const open = client.openProject.bind(client);
  let comes = () => {};
  const asked = vi.fn();
  client.openProject = async (...a) => (asked(), await new Promise<void>((r) => (comes = r)), open(...a));
  await vi.waitFor(() => expect(asked).toHaveBeenCalled());
  const late = drop("c-interview-b");
  comes();
  expect(await switching).toBe(true);
  expect(await late).toBe(false);
  free();
  expect(landed).toEqual([FILM, FILM]);
  expect(s().toast?.text).toMatch(/another version/);
  expect(clips(SHORT)).toEqual(expect.arrayContaining(["c-beach", "c-street"]));
  expect(clips(FILM)).not.toContain("c-beach");
});

it("stays when a typed value can't be saved", async () => {
  const { s } = await opened();
  await s().newVersion("Short");
  s().holdDraft(async () => {}, () => "Finish the number in Speed first.");
  expect(await s().openVersion("main")).toBe(false);
  expect(s().project!.id).toBe(SHORT);
  expect(s().toast?.text).toBe("Finish the number in Speed first.");
});

it("keeps the person's place, and the film's chats", async () => {
  const { s } = await opened();
  s().setDraft?.("Make it shorter");
  s().seek(120);
  s().setZoom(3);
  const chats = s().chats.map((c) => c.id);
  await s().newVersion("Short");
  expect([s().frame, s().zoom, s().chats.map((c) => c.id)]).toEqual([120, 3, chats]);
  s().newChat?.();
  const now = s().chats.map((c) => c.id);
  await s().openVersion("main");
  expect(s().chats.map((c) => c.id)).toEqual(now);
});

it("makes main like another version in one step, which one Undo takes back", async () => {
  const { s, clips, drop } = await opened();
  const before = clips(FILM);
  await s().newVersion("Short");
  await drop("c-street");
  const short = clips(SHORT);
  expect(await s().useAsMain()).toBe(true);
  expect(s().project!.id).toBe(FILM);
  expect(clips(FILM)).toEqual(short);
  expect(s().toast).toMatchObject({ text: "The main version is now like “Short”", undoable: true });
  await s().undo();
  expect(clips(FILM)).toEqual(before);
  expect(clips(SHORT)).toEqual(short);
});

it("gives the line at the top a version's new name at once", async () => {
  const { client, s } = await opened();
  await s().newVersion("Short");
  expect(s().toast?.text).toBe("This is “Short”. The version you had stays as it is.");
  expect(await s().renameVersion("short", "Costs $& more")).toBeNull();
  expect(s().toast?.text).toBe("This is “Costs $& more”. The version you had stays as it is.");
  // Another version's new name is nothing to this line, nor is this one's to a line about something else.
  await client.createVersion(FILM, "Long");
  await s().renameVersion("long", "Longer");
  expect(s().toast?.text).toMatch(/^This is “Costs/);
  s().notify("Deleted “Costs $& more”");
  await s().renameVersion("short", "Short");
  expect(s().toast?.text).toBe("Deleted “Costs $& more”");

  await s().useAsMain();
  await s().renameVersion("short", "Shorter");
  expect(s().toast?.text).toMatch(/^The main version is (now )?like “Shorter”/);

  await client.createVersion(FILM, "From Codex", { author: "codex", at: 1 });
  await s().renameVersion("from-codex", "Theirs");
  expect(s().toast).toMatchObject({ text: "Codex made a new version, “Theirs”.", version: "from-codex" });
});

it("says what others do in another version, once, and offers to open it", async () => {
  const { client, s } = await opened();
  await client.createVersion(FILM, "From Codex", { author: "codex", at: 1 });
  expect(s().toast).toMatchObject({ text: "Codex made a new version, “From Codex”.", version: "from-codex" });
  expect(s().newsIn).toEqual({ "from-codex": "new" });
  await s().openVersion("from-codex");
  expect(s().newsIn).toEqual({});
  const changed = (own: boolean) => {
    for (const hear of (client as unknown as { versionEars: Set<(id: string, n: object) => void> }).versionEars) hear(FILM, { version: s().versions[0]!, what: "changed", own, author: own ? "tomada-desktop" : "codex" });
  };
  s().dismissToast();
  changed(true);
  expect(s().toast).toBeNull();
  changed(false);
  expect(s().toast).toMatchObject({ text: "Codex is changing the main version, not this one.", version: "main" });
  s().dismissToast();
  changed(false);
  expect(s().toast).toBeNull();
  expect(s().newsIn).toEqual({ main: "changed" });
});

/** A turn of the chat that makes a version, and goes on until it is let go. */
const asking = async () => {
  const all = await opened();
  let say: (e: ProviderEvent) => void = () => {};
  let end = () => {};
  const sent: string[] = [];
  Object.assign(all.client, {
    sendAgentMessage: (id: string, _chat: string, _m: unknown, _model: unknown, on: typeof say) => new Promise((done) => ((sent.push(id), (say = on)), (end = () => done({ delivered: true })))),
  });
  all.s().setModel("claude:default");
  const store = all.s();
  store.setDraft("Make a new version of the opening");
  void store.send();
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  const make = async () => {
    await all.client.createVersion(FILM, "New opening", { author: "tomada-desktop-agent-claude", at: 1 });
    say({ type: "version.made", turnId: "", name: "new-opening" });
  };
  return { ...all, sent, make, end: () => end() };
};

it("opens the version its own chat made, where it was asked for, and goes on with the same chat", async () => {
  const { s, make, end, sent } = await asking();
  const chat = s().activeChatId;
  await make();
  await vi.waitFor(() => expect(s().project!.id).toBe(versionId(FILM, "new-opening")));
  // It stays while what the chat does in it comes in ("Updated from agent").
  expect(s().toast).toMatchObject({ text: "This is the new version, “New opening”. The one you had stays as it is.", keep: true });
  expect(s().activeChatId).toBe(chat);
  expect(sent).toEqual([FILM]);
  end();
});

it("only offers it to who has gone elsewhere since", async () => {
  const { s, make, end } = await asking();
  await s().newVersion("Mine");
  await make();
  await vi.waitFor(() => expect(s().toast).toMatchObject({ text: "The chat made a new version, “New opening”.", version: "new-opening" }));
  expect(s().project!.id).toBe(versionId(FILM, "mine"));
  end();
});

it("opens the main version, and says so, when the one that was open is gone after the engine started again", async () => {
  const { client, s } = await opened();
  await s().newVersion("Short");
  const open = client.openProject.bind(client);
  client.openProject = async (id) => {
    if (id === SHORT) throw Object.assign(new Error("no branch \"short\""), { code: "not_found" });
    return open(id);
  };
  await s().reopen();
  expect(s()).toMatchObject({ screen: "editor", project: { id: FILM }, toast: { text: "“Short” didn’t open again. This is the main version.", detailLabel: "Why:" } });
  // Not open yet, it is the one on screen that stays.
  await s().newVersion("Other");
  expect(await s().openVersion("short")).toBe(false);
  expect(s().project!.id).toBe(versionId(FILM, "other"));
  expect(s().toast?.text).toMatch(/^That version didn’t open\./);
});

it("comes back to the version a film was left in, or to main when that is gone", async () => {
  const { client, s } = await opened();
  await s().newVersion("Short");
  s().goHome();
  await s().openProject(FILM);
  expect(s().project!.id).toBe(SHORT);
  s().goHome();
  const open = client.openProject.bind(client);
  client.openProject = async (id) => {
    if (id === SHORT) throw Object.assign(new Error("no branch"), { code: "not_found" });
    return open(id);
  };
  await s().openProject(FILM);
  expect(s()).toMatchObject({ project: { id: FILM }, toast: { text: "“Short”, the version you had open, didn’t open. This is the main version." } });
});

it("leaves the version open that the person looks at when an agent asks for the film, and says which it is", async () => {
  const { store, s } = await opened();
  await s().newVersion("Short");
  const { says } = await watchFilm(store, FILM, { ask: "1", at: 1, alone: false } as never);
  expect(says).not.toMatch(/another film/);
  expect(says).toContain("in its version “Short” (branch short)");
  expect(s().project!.id).toBe(SHORT);
});

it("opens the version that was asked for last, however fast the choices come", async () => {
  const { s } = await opened();
  await s().newVersion("Short");
  await s().newVersion("Long");
  await s().openVersion("main");
  expect(await Promise.all([s().openVersion("short"), s().openVersion("long")])).toEqual([true, true]);
  expect(s().project!.id).toBe(versionId(FILM, "long"));
});

it("stays on Home, and says why, when the whole file is damaged, and leaves the open version alone when only another one is", async () => {
  const { client, s } = await opened();
  await s().newVersion("Short");
  const open = client.openProject.bind(client);
  const damaged = Object.assign(new Error("branch \"a b\" has a name that no branch can have"), { code: "corrupt" });
  client.openProject = async () => Promise.reject(damaged);
  // In the editor: the version on screen stays, with a word on it.
  expect(await s().openVersion("main")).toBe(false);
  expect(s()).toMatchObject({ screen: "editor", project: { id: SHORT } });
  expect(s().toast?.text).toMatch(/^That version didn’t open\. ./);
  // From Home, where it was left in another version: neither opens.
  s().goHome();
  await s().openProject("Film.toma");
  expect(s()).toMatchObject({ screen: "home", busy: null, homeError: expect.stringMatching(/^Tomada can’t read Film\.toma\./) });
  await s().openProject(FILM);
  expect(s()).toMatchObject({ screen: "home", busy: null, homeError: expect.stringMatching(/^Tomada can’t read /) });
  // Mended since, it opens where it was left.
  client.openProject = open;
  await s().openProject(FILM);
  expect(s().project!.id).toBe(SHORT);
});
