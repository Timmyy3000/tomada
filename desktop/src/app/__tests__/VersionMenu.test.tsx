import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { versionId } from "../../domain/versions";
import { createEditorStore, StoreContext } from "../../state/store";
import { nodeModule } from "../../adapter/engine/__tests__/nodeTransport";
import { ActionStatus } from "../ActionStatus";
import { lastChange, VersionMenu } from "../VersionMenu";

const FILM = "p-walkthrough";
async function setup() {
  const client = new FixtureClient();
  const store = createEditorStore(client);
  await store.getState().openProject(FILM);
  render(
    <StoreContext.Provider value={store}>
      <VersionMenu />
      <ActionStatus />
    </StoreContext.Provider>,
  );
  const button = () => screen.getByRole("button", { name: /^Version: / });
  return { client, store, user: userEvent.setup(), button, id: () => store.getState().project!.id };
}

it("says which version is open, and makes, opens and renames them", async () => {
  const { user, button, id } = await setup();
  expect(button()).toHaveAccessibleName("Version: Main version");
  await user.click(button());
  expect(screen.getAllByRole("menuitemradio").map((r) => r.getAttribute("aria-checked"))).toEqual(["true"]);
  expect(screen.queryByRole("menuitem", { name: "Use as the main version" })).toBeNull();
  await user.click(screen.getByRole("menuitem", { name: "New version from this one" }));
  const field = screen.getByRole("textbox", { name: "Name of the new version" });
  expect(field).toHaveValue("Version 2");
  await user.clear(field);
  expect(screen.getByRole("button", { name: "Make version" })).toBeDisabled();
  await user.type(field, "  Short   cut {Enter}");
  await waitFor(() => expect(id()).toBe(versionId(FILM, "short-cut")));
  expect(button()).toHaveAccessibleName("Version: Short cut");

  await user.click(button());
  await user.click(screen.getByRole("menuitem", { name: "Rename Short cut" }));
  await user.clear(screen.getByRole("textbox"));
  await user.type(screen.getByRole("textbox"), "Shorter{Enter}");
  // Back in the list, where it has its new name; the version is the same one.
  await user.click(await screen.findByRole("menuitemradio", { name: /^Shorter/ }));
  expect(id()).toBe(versionId(FILM, "short-cut"));
  await user.click(button());
  await user.click(screen.getByRole("menuitemradio", { name: /^Main version/ }));
  await waitFor(() => expect(id()).toBe(FILM));
});

it("asks before it makes main like this one, and says what stays", async () => {
  const { user, button, store, id } = await setup();
  await act(async () => void (await store.getState().newVersion("Short")));
  await act(async () => void (await store.getState().edit({ type: "delete", clipIds: ["c-street"] }, "Deleted street.mov")));
  const ask = async () => {
    await user.click(button());
    await user.click(screen.getByRole("menuitem", { name: "Use as the main version" }));
    return screen.getByRole("alertdialog", { name: "Use “Short” as the main version?" });
  };
  await user.click(within(await ask()).getByRole("button", { name: "Cancel" }));
  expect(id()).toBe(versionId(FILM, "short"));
  const dialog = await ask();
  expect(dialog).toHaveTextContent(/“Short” stays as well.*one Undo brings it back/);
  await user.click(within(dialog).getByRole("button", { name: "Use as the main version" }));
  await waitFor(() => expect(id()).toBe(FILM));
  expect(store.getState().project!.sequence.clips.map((c) => c.id)).not.toContain("c-street");
  expect(await screen.findByRole("button", { name: "Undo" })).toBeInTheDocument();
});

it("names the last Tomada that can't open a project once a version was used as main", async () => {
  const { readFile } = await nodeModule<{ readFile(p: string, as: "utf8"): Promise<string> }>("node:fs/promises");
  // The one before the release that brought it, whichever that turns out to be; until then the newest there is.
  const [with_, before] = (await readFile("../CHANGELOG.md", "utf8")).split(/^## /m).slice(1).flatMap((s, i, all) => (s.includes("**Use as the main version** takes one over") ? [s, all[i + 1]!] : []));
  const last = `${before!.split(" ")[0]} and older can`;
  expect(with_).toContain(last);
  const { user, button, store } = await setup();
  await act(async () => void (await store.getState().newVersion("Short")));
  await user.click(button());
  await user.click(screen.getByRole("menuitem", { name: "Use as the main version" }));
  expect(screen.getByRole("alertdialog")).toHaveTextContent(`Tomada ${last}`);
});

it("marks what an agent did elsewhere until it is opened", async () => {
  const { user, button, client, id } = await setup();
  await act(async () => void (await client.createVersion(FILM, "By Codex", { author: "codex", at: Date.now() })));
  expect(button()).toHaveAccessibleName(/Something is new in another version$/);
  await user.click(button());
  expect(screen.getByRole("menuitemradio", { name: /^By Codex.*New$/ })).toBeInTheDocument();
  await user.keyboard("{Escape}");
  await user.click(screen.getByRole("button", { name: "Open it" }));
  await waitFor(() => expect(id()).toBe(versionId(FILM, "by-codex")));
  expect(button()).toHaveAccessibleName("Version: By Codex");
});

it("says when a version was last changed", () => {
  const now = new Date(2026, 11, 27, 14, 0).getTime();
  expect([10_000, 12 * 60_000, 5 * 3600_000, 24 * 3600_000, 3 * 86_400_000].map((ago) => lastChange(now - ago, now).replace(/,.*/, ""))).toEqual(["Just now", "12 min ago", "Today", "Yesterday", "3 days ago"]);
});
