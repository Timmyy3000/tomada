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
    await waitFor(() => expect(rows()).toHaveLength(502), { timeout: 15_000 });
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

  const press = (name: string, button = "Go back here") => within(row(name)).getByRole("button", { name: button, hidden: true });
  const three = async (store: Store) => {
    await remove(store, "c-beach", "beach.mov");
    await remove(store, "c-still", "still.png");
    await remove(store, "c-product", "product.mp4");
    await waitFor(() => expect(reads()).toEqual(["NOW", "Deleted product.mp4", "Deleted still.png", "Deleted beach.mov", "Project created"]));
  };

  it("brings back the step whose button is pressed, not the one that was undone last", async () => {
    const { store, user } = await setup();
    await remove(store, "c-beach", "beach.mov");
    const then = clips(store);
    await act(async () => void (await store.getState().undo()));
    await remove(store, "c-still", "still.png");
    await act(async () => void (await store.getState().undo()));
    await waitFor(() => expect(reads()).toEqual(["- Deleted still.png", "- Deleted beach.mov", "NOW", "Project created"]));
    await user.click(press("Deleted beach.mov", "Bring back"));
    expect(clips(store)).toEqual(then);
  });

  it("takes a double press, or a key held down, for one", async () => {
    const { store } = await setup();
    await three(store);
    const goTo = vi.spyOn(store.getState().client as FixtureClient, "goTo");
    await act(async () => void fireEvent.click(press("Deleted still.png"), { detail: 1 }));
    await waitFor(() => expect(reads()[1]).toBe("Went back to “Deleted still.png”"));
    // The list has moved under the pointer: the second press is on another row.
    await act(async () => void fireEvent.click(press("Deleted beach.mov"), { detail: 2 }));
    expect(goTo).toHaveBeenCalledTimes(1);
    act(() => list().focus());
    await act(async () => void fireEvent.keyDown(list(), { key: "End" }));
    await act(async () => void fireEvent.keyDown(list(), { key: "Enter", repeat: true }));
    expect(goTo).toHaveBeenCalledTimes(1);
    await act(async () => void fireEvent.keyDown(list(), { key: "Enter" }));
    expect(goTo.mock.calls.map((c) => c[1])).toEqual([2, 0]);
  });

  it("keeps the mark on the step gone to, so that a second Enter is for no other", async () => {
    const { store } = await setup();
    await remove(store, "c-beach", "beach.mov");
    const then = clips(store);
    await remove(store, "c-still", "still.png");
    await act(async () => void (await store.getState().undo()));
    await act(async () => void (await store.getState().undo()));
    await waitFor(() => expect(reads()).toEqual(["- Deleted still.png", "- Deleted beach.mov", "NOW", "Project created"]));
    act(() => list().focus());
    const key = (name: string) => act(async () => void fireEvent.keyDown(list(), { key: name }));
    await key("ArrowDown"); // shows the mark
    await key("Home");
    await key("ArrowDown");
    await key("Enter");
    await waitFor(() => expect(reads()).not.toContain("- Deleted beach.mov"));
    expect(clips(store)).toEqual(then);
    await key("Enter");
    await act(async () => void (await new Promise((r) => setTimeout(r, 50))));
    expect(clips(store)).toEqual(then);
  });

  it("goes nowhere else until the step is made and listed", async () => {
    const { store, client } = await setup();
    await three(store);
    const goTo = vi.spyOn(client, "goTo");
    const read = client.historyPage.bind(client);
    let list = () => {};
    const held = new Promise<void>((r) => (list = r));
    client.historyPage = (id, before) => held.then(() => read(id, before));
    await act(async () => {
      fireEvent.click(press("Deleted still.png"));
      fireEvent.click(press("Deleted beach.mov"));
    });
    expect(store.getState().toast?.text).toBe("Went back to “Deleted still.png”");
    // Made, but the list doesn't have it yet.
    await act(async () => void fireEvent.click(press("Deleted beach.mov")));
    expect(goTo).toHaveBeenCalledTimes(1);
    await act(async () => list());
    await waitFor(() => expect(reads()[1]).toBe("Went back to “Deleted still.png”"));
    await act(async () => void fireEvent.click(press("Deleted beach.mov")));
    expect(goTo).toHaveBeenCalledTimes(2);
  });

  it("says that it is reading, and counts nothing from a list the film is ahead of", async () => {
    const { store, client } = await setup();
    await three(store);
    const read = client.historyPage.bind(client);
    let go = () => {};
    const held = new Promise<void>((r) => (go = r));
    client.historyPage = (id, before) => held.then(() => read(id, before));
    fireEvent.pointerEnter(row("Deleted beach.mov"));
    expect(foot()).toMatch(/^Takes out 2 edits/);
    await act(async () => void (await store.getState().edit({ type: "move", clipIds: ["c-street"], delta: 1 }, "Moved", "Move")));
    expect(screen.queryByText(/Takes out/)).toBeNull();
    expect(row("Deleted still.png")).not.toHaveAttribute("data-change");
    expect(await screen.findByText("Reading the newest steps")).toBeVisible();
    await act(async () => go());
    await waitFor(() => expect(foot()).toMatch(/^Takes out 3 edits/));
  });

  it("says that it is reading before there is a list, and never that there are no edits", async () => {
    const client = new FixtureClient();
    const read = client.historyPage.bind(client);
    let go = () => {};
    const held = new Promise<void>((r) => (go = r));
    client.historyPage = (id, before) => held.then(() => read(id, before));
    await setup(client);
    expect(await screen.findByText("Reading the history")).toBeVisible();
    expect(screen.queryByText("No edits yet")).toBeNull();
    await act(async () => go());
    expect(await screen.findByText("No edits yet")).toBeVisible();
    expect(screen.queryByText("Reading the history")).toBeNull();
  });

  it("keeps a line open, and the mark where it is, when older steps join it", async () => {
    const client = new FixtureClient();
    const at = Date.now();
    // One line of an agent's, over two pages.
    const all: HistoryRow[] = Array.from({ length: 8 }, (_, i) => ({ id: i, kind: i ? "edit" : "create", at: at - (8 - i) * 1000, ...(i ? { parent: i - 1, label: `Cut ${i}`, author: i === 7 ? "tomada-desktop" : "codex-mcp-client" } : {}) }));
    let older = () => {};
    const held = new Promise<void>((r) => (older = r));
    client.historyPage = async (_id, before) => {
      if (before === undefined) return { rows: all.slice(4).reverse(), next: 4 };
      await held;
      return { rows: all.slice(0, 4).reverse() };
    };
    await setup(client);
    await waitFor(() => expect(rows()).toHaveLength(2));
    const key = (k: string) => act(async () => void fireEvent.keyDown(list(), { key: k }));
    const marked = () => document.getElementById(list().getAttribute("aria-activedescendant")!)!;
    act(() => list().focus());
    for (const k of ["ArrowDown", "ArrowDown", "ArrowRight", "ArrowDown", "ArrowDown"]) await key(k);
    expect(rows()).toHaveLength(5);
    expect(marked()).toHaveAccessibleName(/^Cut 5/);
    await act(async () => older());
    await waitFor(() => expect(rows()).toHaveLength(9));
    expect(row("Cut 6")).toHaveAttribute("aria-expanded", "true");
    expect(marked()).toHaveAccessibleName(/^Cut 5/);
    // And on the line itself.
    await key("ArrowLeft");
    expect(marked()).toBe(row("Cut 6"));
    await key("ArrowLeft");
    expect(rows()).toHaveLength(3);
  });
});
