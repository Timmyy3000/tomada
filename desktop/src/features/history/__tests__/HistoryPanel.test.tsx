import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { EditorShell } from "../../../app/EditorShell";
import { useLayout } from "../../../app/layout/store";
import { isVisible } from "../../../app/layout/model";
import type { HistoryRow } from "../../../domain/history";
import { createEditorStore, StoreContext } from "../../../state/store";

vi.setConfig({ testTimeout: 30_000 });

async function setup(client = new FixtureClient(), opened = true) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <EditorShell />
    </StoreContext.Provider>,
  );
  const user = userEvent.setup({ delay: null });
  if (opened) await user.click(button());
  return { store, client, user };
}
type Store = Awaited<ReturnType<typeof setup>>["store"];
const button = () => within(screen.getByRole("banner")).getByRole("button", { name: "History" });
const list = () => screen.getByRole("tree", { name: "Steps, the newest first" });
const rows = () => within(list()).queryAllByRole("treeitem");
/** The list as it reads: "Now" where it is, and a dash before what is not in the film. */
const reads = () => [...list().querySelectorAll('[role="treeitem"], [class*="now"]')].map((e) => (e.role === "treeitem" ? `${e.hasAttribute("data-out") ? "- " : ""}${e.querySelector('[class*="name"]')!.textContent}${e.querySelector('[class*="count"]')?.textContent ?? ""}` : "NOW"));
const row = (name: string) => rows().find((r) => r.querySelector('[class*="name"]')!.textContent === name)!;
const foot = () => screen.getByText(/stay in this list|one Undo takes it back|stays as it is/).textContent;
const remove = (store: Store, id: string, name: string) => act(async () => void (await store.getState().edit({ type: "delete", clipIds: [id] }, `Deleted ${name}`, `Delete ${name}`)));
const clips = (store: Store) => store.getState().project!.sequence.clips.map((c) => c.id);

describe("the History panel", () => {
  it("opens as a tab beside Agent with its button or Ctrl+H, and closing it shows what was there", async () => {
    const { user } = await setup(undefined, false);
    const shown = (p: "agent" | "history") => isVisible(useLayout.getState().layout, p);
    expect(button()).toHaveAttribute("aria-expanded", "false");
    await user.click(button());
    expect(button()).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("tab", { name: "History" })).toHaveAttribute("aria-selected", "true");
    await user.click(screen.getByRole("button", { name: "Close History" }));
    expect(shown("agent")).toBe(true);
    expect(screen.queryByRole("tab", { name: "History" })).toBeNull();
    act(() => useLayout.getState().setCollapsed("right", true));
    fireEvent.keyDown(document.body, { key: "h", ctrlKey: true });
    await waitFor(() => expect(shown("history")).toBe(true));
    fireEvent.keyDown(document.body, { key: "h", ctrlKey: true });
    // The column was closed before, and is again.
    expect(useLayout.getState().layout.right.collapsed).toBe(true);
  });

  it("says so when there is nothing yet, and lists each edit as it is made", async () => {
    const { store } = await setup();
    expect(await screen.findByText("No edits yet")).toBeVisible();
    await remove(store, "c-beach", "beach.mov");
    await waitFor(() => expect(reads()).toEqual(["NOW", "Deleted beach.mov", "Project created"]));
    expect(screen.queryByText("No edits yet")).toBeNull();
  });

  it("keeps what is undone in its place, above Now, and brings it back", async () => {
    const { store, user } = await setup();
    const all = clips(store);
    await remove(store, "c-beach", "beach.mov");
    await remove(store, "c-still", "still.png");
    await act(async () => void (await store.getState().undo()));
    await waitFor(() => expect(reads()).toEqual(["- Deleted still.png", "NOW", "Deleted beach.mov", "Project created"]));
    fireEvent.pointerEnter(row("Deleted still.png"));
    expect(foot()).toBe("Brings back 1 editEverything else stays as it is.");
    // One Redo away: that, and no step of its own.
    await user.click(within(row("Deleted still.png")).getByRole("button", { name: "Bring back", hidden: true }));
    await waitFor(() => expect(reads()).toEqual(["NOW", "Deleted still.png", "Deleted beach.mov", "Project created"]));
    expect(clips(store)).toHaveLength(all.length - 2);
  });

  it("goes back in one click after saying what that takes out, loses nothing, and one Undo takes it back", async () => {
    const { store, user } = await setup();
    const all = clips(store);
    await remove(store, "c-beach", "beach.mov");
    const then = clips(store);
    await remove(store, "c-still", "still.png");
    await remove(store, "c-product", "product.mp4");
    const now = clips(store);
    await waitFor(() => expect(rows()).toHaveLength(4));
    expect(within(row("Deleted product.mp4")).queryByRole("button", { hidden: true })).toBeNull(); // the film is here
    fireEvent.pointerEnter(row("Deleted beach.mov"));
    expect(foot()).toBe("Takes out 2 editsAll yours. They stay in this list.");
    expect(row("Deleted still.png")).toHaveAttribute("data-change", "out");
    expect(row("Deleted beach.mov")).not.toHaveAttribute("data-change");
    await user.click(within(row("Deleted beach.mov")).getByRole("button", { name: "Go back here", hidden: true }));
    expect(clips(store)).toEqual(then);
    expect(store.getState().toast).toMatchObject({ text: "Went back to “Deleted beach.mov”", undoable: true });
    await waitFor(() => expect(reads()).toEqual(["NOW", "Went back to “Deleted beach.mov”", "- Deleted product.mp4", "- Deleted still.png", "Deleted beach.mov", "Project created"]));
    await act(async () => void (await store.getState().undo()));
    expect(clips(store)).toEqual(now);
    await waitFor(() => expect(reads().slice(0, 3)).toEqual(["- Went back to “Deleted beach.mov”", "NOW", "Deleted product.mp4"]));
    await user.click(within(row("Project created")).getByRole("button", { name: "Go back here", hidden: true }));
    expect(clips(store)).toEqual(all);
    expect(store.getState().toast?.text).toBe("Went back to the start");
  });

  it("works from the keyboard: the first key marks, arrows move and open, Enter goes back", async () => {
    const { store } = await setup();
    for (let i = 0; i < 3; i++) await act(async () => void (await store.getState().edit({ type: "move", clipIds: ["c-beach"], delta: 1 }, "Moved beach.mov", "Move beach.mov")));
    await remove(store, "c-still", "still.png");
    await waitFor(() => expect(reads()).toEqual(["NOW", "Deleted still.png", "Moved beach.mov3 edits", "Project created"]));
    const marked = () => document.getElementById(list().getAttribute("aria-activedescendant")!)!;
    const press = (key: string) => act(async () => void fireEvent.keyDown(list(), { key }));
    act(() => list().focus());
    await press("Enter");
    expect(marked()).toBe(row("Deleted still.png"));
    expect(rows()).toHaveLength(3);
    await press("ArrowDown");
    await press("ArrowRight");
    expect(marked()).toHaveAttribute("aria-expanded", "true");
    expect(rows()).toHaveLength(6);
    await press("ArrowDown");
    await press("ArrowDown");
    // The second of the three: takes one of them out, and the deletion.
    expect(foot()).toBe("Takes out 2 editsAll yours. They stay in this list.");
    await press("Enter");
    await waitFor(() => expect(reads().slice(0, 4)).toEqual(["NOW", "Went back to “Moved beach.mov”", "- Deleted still.png", "Moved beach.mov2 of 3 edits"]));
  });

  it("marks an agent's steps, puts a request's in one line, and reads a long history a page at a time", async () => {
    const client = new FixtureClient();
    const at = Date.now();
    const all: HistoryRow[] = Array.from({ length: 1000 }, (_, i) => ({ id: i, kind: i ? "edit" : "create", at: at - (1000 - i) * 1000, ...(i ? { parent: i - 1, label: `Cut ${i}`, author: i > 500 ? "tomada-desktop-agent-claude" : i % 2 ? "codex-mcp-client" : "tomada-desktop" } : {}) }));
    const asked: (number | undefined)[] = [];
    client.historyPage = async (_id, before = Infinity) => {
      asked.push(before === Infinity ? undefined : before);
      const page = all.filter((r) => r.id < before).reverse().slice(0, 100);
      return { rows: page, ...(page.at(-1)!.id ? { next: page.at(-1)!.id } : {}) };
    };
    await setup(client);
    // Nothing here has a height, so it reads until the start.
    await waitFor(() => expect(rows()).toHaveLength(502));
    expect(new Set(asked).size).toBe(10);
    expect(rows()[0]).toHaveAccessibleName(/^Cut 999, 499 edits, Claude Code, .*the film is here$/);
    expect(rows()[0]!.querySelector("svg")).toBeInTheDocument();
    expect(row("Cut 500").querySelector("svg")).toBeNull();
    expect(row("Cut 499")).toHaveAccessibleName(/Codex/);
  });

  it("says when it can't be read, and tries again when asked", async () => {
    const client = new FixtureClient();
    const read = client.historyPage.bind(client);
    client.historyPage = async () => {
      throw new Error("The disk didn’t answer");
    };
    const { user } = await setup(client);
    expect(await screen.findByRole("alert")).toHaveTextContent("The history couldn’t be read");
    client.historyPage = read;
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("No edits yet")).toBeVisible();
  });
});
