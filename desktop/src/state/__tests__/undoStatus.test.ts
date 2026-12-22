import { expect, it } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import type { EditResult } from "../../adapter/client";
import { createEditorStore } from "../store";

const opened = async (over: Partial<FixtureClient & { bringBack(id: string): Promise<EditResult | null> }>) => {
  const client = Object.assign(new FixtureClient(), over);
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  return { client, s: () => store.getState() };
};
const refused = (code: string) => async () => {
  throw Object.assign(new Error(code), { code });
};

it("says a change is in the way only when one is, not when the engine stopped or took too long", async () => {
  const way = await opened({ bringBack: refused("invalid_op") });
  expect(await way.s().bringBack()).toBe(false);
  expect(way.s().toast?.text).toMatch(/^It doesn’t fit with what you changed since\./);
  for (const code of ["timeout", "engine_exited"]) {
    const other = await opened({ bringBack: refused(code) });
    expect(await other.s().bringBack()).toBe(false);
    expect(other.s().toast?.text).not.toMatch(/doesn’t fit/);
  }
  const none = await opened({ bringBack: async () => null });
  await none.s().bringBack();
  expect(none.s().toast?.text).toBe("There’s nothing undone left to bring back.");
});

it("offers no Undo for what made no step, and drops \"Took back\" once it is made again", async () => {
  const { client, s } = await opened({});
  const apply = client.applyEdit.bind(client);
  client.applyEdit = async (...a) => ({ ...(await apply(...a)), local: true });
  await s().edit({ type: "track", trackId: s().project!.sequence.tracks[0]!.id, patch: { hidden: true } }, "Hid V2");
  expect(s().toast).toMatchObject({ text: "Hid V2", undoable: false });
  client.applyEdit = apply;
  await s().edit({ type: "delete", clipIds: ["c-beach"] }, "Deleted beach.mov");
  const undo = client.undo.bind(client);
  client.undo = async (id) => ({ ...(await undo(id))!, undone: { label: "music", agent: true } });
  await s().undo();
  expect(s().toast).toMatchObject({ offer: "redo" });
  expect(await s().redo()).toBe(true);
  expect(s().toast).toBeNull();
  // Nor does an edit's status stay, whose Undo would take back what was made again.
  await s().undo();
  await s().edit({ type: "track", trackId: s().project!.sequence.tracks[0]!.id, patch: { hidden: false } }, "Showed V2");
  client.redo = async () => ({ sequence: s().project!.sequence, canUndo: true, canRedo: false });
  expect(s().toast).toMatchObject({ undoable: true });
  expect(await s().redo()).toBe(true);
  expect(s().toast).toBeNull();
});
