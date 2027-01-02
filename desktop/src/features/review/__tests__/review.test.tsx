import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { EditorShell } from "../../../app/EditorShell";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { parseReview, type ReviewNote } from "../../../domain/review";
import { createEditorStore, StoreContext } from "../../../state/store";
import { useReview } from "../store";

vi.setConfig({ testTimeout: 30_000 });

const SIZE = { left: 0, top: 0, width: 1000, height: 500, right: 1000, bottom: 500, x: 0, y: 0, toJSON: () => ({}) } as DOMRect;
let copied = "";
beforeEach(() => {
  localStorage.clear();
  copied = "";
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(SIZE);
});
afterEach(() => {
  vi.restoreAllMocks();
  useReview.setState({ on: false, film: null, draft: null, file: null, tool: "pen", keepPlaying: false, hideDone: false });
});

async function open(client = new FixtureClient()) {
  const store = createEditorStore(client);
  await store.getState().loadHome();
  const id = store.getState().recents.find((r) => r.name === "First walkthrough")!.id;
  await store.getState().openProject(id);
  const user = userEvent.setup();
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (t: string) => void (copied = t) } });
  const view = render(
    <StoreContext.Provider value={store}>
      <EditorShell />
    </StoreContext.Provider>,
  );
  await waitFor(() => expect(useReview.getState().status).toBe("ready"));
  return { client, store, user, id, view, s: () => store.getState() };
}
const onDisk = (client: FixtureClient, id: string) => {
  const p = parseReview(client.reviews.get(id)?.text ?? null);
  return p.kind === "ready" ? p.file : null;
};
const rows = () => within(screen.getByRole("list", { name: "Notes" })).getAllByRole("listitem");
const field = () => screen.getByRole("textbox", { name: "Note" });
const enter = async (user: ReturnType<typeof userEvent.setup>) => {
  await user.click(screen.getByRole("button", { name: /^Review( R)?$/ }));
  await screen.findByRole("complementary", { name: "Review" });
};
function drag(from: [number, number], to: [number, number], keys: { shiftKey?: boolean; ctrlKey?: boolean } = {}) {
  const canvas = document.querySelector("[data-review-canvas]")!;
  const at = ([x, y]: [number, number]) => ({ clientX: x * 1000, clientY: y * 500, button: 0, pointerId: 1, ...keys });
  fireEvent.pointerDown(canvas, at(from));
  fireEvent.pointerMove(canvas, at(to));
  fireEvent.pointerUp(canvas, at(to));
}

describe("writing a note", () => {
  it("a letter starts one at the picture on screen, the film stops, and Enter saves it and plays on", async () => {
    const { user, s, client, id } = await open();
    await enter(user);
    act(() => (s().seek(90), s().setPlaying(true)));
    await user.keyboard("fast cut");
    expect(s().playing).toBe(false);
    expect(s().expanded).toBe(false);
    expect(field()).toHaveValue("fast cut");
    const frame = s().frame;
    await user.keyboard("{Enter}");
    expect(s().playing).toBe(true);
    await waitFor(() => expect(onDisk(client, id)?.notes).toHaveLength(1));
    expect(onDisk(client, id)!.notes[0]).toMatchObject({ text: "fast cut", film_frame: frame, state: "open", opening: 1, review: 1 });
    expect(rows()).toHaveLength(1);
    // Space plays with the empty field in focus, and nothing of this is in the film's undo.
    await user.keyboard(" ");
    expect(s().playing).toBe(false);
    expect(s().canUndo).toBe(false);
  });
  it("a drag draws at the picture that was pressed on; Ctrl+Z takes the line back, Esc everything", async () => {
    const { user, s } = await open();
    await enter(user);
    act(() => s().seek(60));
    drag([0.1, 0.2], [0.5, 0.6], { shiftKey: true });
    drag([0.2, 0.2], [0.4, 0.4], { ctrlKey: true });
    expect(useReview.getState().draft).toMatchObject({ frame: 60, shapes: [{ kind: "arrow", points: [[0.1, 0.2], [0.5, 0.6]] }, { kind: "box" }] });
    expect(document.activeElement).toBe(field());
    await user.keyboard("{Control>}z{/Control}");
    expect(useReview.getState().draft!.shapes).toHaveLength(1);
    await user.keyboard("{Escape}");
    expect(useReview.getState().draft).toBeNull();
    expect(useReview.getState().on).toBe(true);
    await user.keyboard("{Escape}");
    expect(useReview.getState().on).toBe(false);
  });
  it("a press that draws nothing starts nothing, and the film goes on", async () => {
    const { user, s } = await open();
    await enter(user);
    act(() => s().setPlaying(true));
    drag([0.1, 0.2], [0.101, 0.2]);
    expect(useReview.getState().draft).toBeNull();
    expect(s().playing).toBe(true);
  });
  it("with Keep playing the film runs on, and the note keeps the picture where it began", async () => {
    const { user, s } = await open();
    await enter(user);
    await user.click(screen.getByRole("switch", { name: "Keep playing" }));
    act(() => (s().seek(30), s().setPlaying(true)));
    const at = s().frame;
    await user.type(field(), "x");
    act(() => s().seek(120));
    expect(s().playing).toBe(true);
    expect(useReview.getState().draft!.frame).toBeLessThan(120);
    expect(useReview.getState().draft!.frame).toBeGreaterThanOrEqual(at);
  });
  it("is there again after a crash: what was being typed, and what wasn't on the disk yet", async () => {
    const first = await open();
    await enter(first.user);
    vi.spyOn(first.client, "reviewWrite").mockRejectedValue(new Error("the disk is full"));
    await first.user.keyboard("Not on the disk{Enter}");
    expect(await screen.findByText(/Not saved yet: the disk is full/)).toBeInTheDocument();
    expect(rows()).toHaveLength(1);
    await first.user.keyboard("half a sen");
    first.view.unmount();
    useReview.setState({ on: false, draft: null, file: null, film: null });
    const again = await open();
    expect(useReview.getState().draft?.text).toBe("half a sen");
    await waitFor(() => expect(onDisk(again.client, again.id)?.notes.map((n) => n.text)).toEqual(["Not on the disk"]));
  });
});

describe("the notes", () => {
  const add = async (user: ReturnType<typeof userEvent.setup>, s: () => { seek: (f: number) => void }, frame: number, text: string) => {
    act(() => s().seek(frame));
    await user.type(field(), `${text}{Enter}`);
  };
  it("stand in the order of the film; one shows its place, and leads to its shot in the editor", async () => {
    const { user, s } = await open();
    await enter(user);
    await add(user, s, 200, "late");
    await add(user, s, 40, "early");
    expect(rows().map((r) => r.textContent)).toEqual([expect.stringContaining("early"), expect.stringContaining("late")]);
    await user.click(screen.getAllByRole("button", { name: /^Show the note/ })[1]!);
    expect(s().frame).toBe(200);
    await user.click(screen.getByRole("button", { name: /Edit this shot/ }));
    expect(useReview.getState().on).toBe(false);
    expect(s().frame).toBe(200);
    expect(s().selectedClipIds).toHaveLength(1);
    expect(screen.getByRole("button", { name: /^Edit/, pressed: true })).toBeInTheDocument();
  });
  it("can be changed, ticked off, deleted and brought back", async () => {
    const { user, s, client, id } = await open();
    await enter(user);
    await add(user, s, 40, "first");
    await user.click(screen.getByRole("button", { name: /^Show the note/ }));
    await user.click(screen.getByRole("button", { name: "Change the note" }));
    await user.keyboard(" words{Enter}");
    await waitFor(() => expect(onDisk(client, id)!.notes[0]!.text).toBe("first words"));
    await user.click(screen.getByRole("checkbox"));
    expect(screen.getByText("0 open, 1 done")).toBeInTheDocument();
    await user.click(screen.getByRole("checkbox"));
    expect(screen.getByText("1 open")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Delete the note" }));
    await user.click(await screen.findByRole("button", { name: "Undo", hidden: false }));
    await waitFor(() => expect(onDisk(client, id)!.notes).toHaveLength(1));
  });
  it("finish copies what is open; an agent's answer settles it, and Reopen asks again", async () => {
    const { user, s, client, id, store } = await open();
    await enter(user);
    await add(user, s, 40, "Move the caption up.");
    await add(user, s, 80, "Too dark.");
    await user.click(screen.getByRole("button", { name: "Finish review" }));
    expect(await screen.findByText(/2 open notes are copied/, {}, { timeout: 5000 })).toBeInTheDocument();
    const note = onDisk(client, id)!.notes[0] as ReviewNote;
    expect(copied).toContain("   > Move the caption up.");
    expect(copied).toContain(`answers/${note.id}-1.json`);
    client.reviews.get(id)!.answers[`${note.id}-1.json`] = '{"fixed":"Moved it up by 80 pixels."}';
    const { sync, leaveReview } = await import("../store");
    await act(() => sync(store));
    act(() => leaveReview());
    await enter(user);
    expect(screen.getByText("1 open")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /1 note fixed since your last review/ }));
    expect(screen.getByText("Fixed: Moved it up by 80 pixels.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Reopen" }));
    await user.keyboard("Still over the mast.{Enter}");
    expect(await screen.findByText("Opened again: Still over the mast.")).toBeInTheDocument();
    await act(() => sync(store));
    expect(onDisk(client, id)!.notes[0]).toMatchObject({ state: "open", opening: 2, comments: [{ text: "Still over the mast." }] });
  });
  it("are joined with what somebody else wrote meanwhile", async () => {
    const { user, s, client, id } = await open();
    await enter(user);
    await add(user, s, 40, "mine");
    await waitFor(() => expect(onDisk(client, id)?.notes).toHaveLength(1));
    const r = client.reviews.get(id)!;
    const theirs = JSON.parse(r.text!) as { notes: { id: string; text: string }[] };
    theirs.notes.push({ ...theirs.notes[0]!, id: "n-other", text: "theirs" });
    Object.assign(r, { text: JSON.stringify(theirs), turn: r.turn + 1 });
    await add(user, s, 80, "mine too");
    await waitFor(() => expect(onDisk(client, id)!.notes.map((n) => n.text).sort()).toEqual(["mine", "mine too", "theirs"]));
    await waitFor(() => expect(rows()).toHaveLength(3));
  });
  it("an answer that is read while it is still being written counts once it is whole", async () => {
    const { user, s, client, id, store } = await open();
    await enter(user);
    await add(user, s, 40, "Too dark.");
    await waitFor(() => expect(onDisk(client, id)?.notes).toHaveLength(1));
    const { answers } = client.reviews.get(id)!;
    const name = `${onDisk(client, id)!.notes[0]!.id}-1.json`;
    const { sync } = await import("../store");
    for (const part of ["", "{", '{"fixed":"Made it li']) {
      answers[name] = part;
      await act(() => sync(store));
      expect(onDisk(client, id)!.notes[0]!.state).toBe("open");
    }
    answers[name] = '{"fixed":"Made it lighter."}';
    await act(() => sync(store));
    expect(onDisk(client, id)!.notes[0]).toMatchObject({ state: "settled", settled: [{ by: "agent", says: "Made it lighter." }] });
  });
  it("belong to the film's file: one of another name starts without any, and theirs stay as they are", async () => {
    const { user, s, client, id, store } = await open();
    await enter(user);
    await add(user, s, 40, "of the first");
    await waitFor(() => expect(onDisk(client, id)?.notes).toHaveLength(1));
    const was = client.reviews.get(id)!.text;
    client.putFilm({ ...structuredClone(s().project!), id: "p-copy", name: "A copy", path: "~/Tomada/A copy.toma" }, new Map());
    await act(() => store.getState().openProject("p-copy"));
    await waitFor(() => expect(useReview.getState()).toMatchObject({ film: "p-copy", status: "ready" }));
    expect(useReview.getState().file!.notes).toEqual([]);
    expect(client.reviews.get("p-copy")!.text).toBeNull();
    expect(client.reviews.get(id)!.text).toBe(was);
  });
  it("find their shots when the film is made anew under its name, with Tomada open and after it was closed", async () => {
    const first = await open();
    const { user, s, client, id, store } = first;
    await enter(user);
    const clip = s().project!.sequence.clips.find((c) => !c.still && !c.text && c.duration > 20 && s().project!.media.find((m) => m.id === c.assetId)?.kind === "video")!;
    await add(user, s, clip.start + 10, "on this shot");
    const own = onDisk(client, id)!.notes[0]!;
    expect(own.clip).toMatchObject({ id: clip.id });
    // As a script does it: all clips out and in again, with ids of its own, and everything a second later.
    const film = structuredClone(s().project!);
    film.sequence.clips = film.sequence.clips.map((c, i) => ({ ...c, id: `made-${i}`, start: c.start + 30 }));
    client.putFilm(film, new Map());
    act(() => store.setState({ project: film, replaced: s().replaced + 1 }));
    await user.click(screen.getByRole("button", { name: /^Show the note/ }));
    expect(s().frame).toBe(clip.start + 40);
    expect(screen.queryByText(/This shot/)).toBeNull();
    first.view.unmount();
    useReview.setState({ on: false, draft: null, file: null, film: null });
    await open(client);
    const { placesOf } = await import("../store");
    const { file } = useReview.getState();
    expect(placesOf(file!, film).get(own.id)).toMatchObject({ state: "here", frame: clip.start + 40 });
    expect(onDisk(client, id)!.notes[0]).toMatchObject({ film_frame: clip.start + 10, state: "open" });
  });
  it("of a newer Tomada are left alone", async () => {
    const client = new FixtureClient();
    vi.spyOn(client, "reviewLook").mockResolvedValue({ film: "f.toma", folder: "f.toma.review", stamp: "1", text: '{"version":2}', answers: {} });
    const wrote = vi.spyOn(client, "reviewWrite");
    const store = createEditorStore(client);
    await store.getState().loadHome();
    await store.getState().openProject(store.getState().recents[0]!.id);
    render(
      <StoreContext.Provider value={store}>
        <EditorShell />
      </StoreContext.Provider>,
    );
    await waitFor(() => expect(useReview.getState().status).toBe("newer"));
    const user = userEvent.setup();
    await enter(user);
    expect(screen.getByText("These notes are from a newer Tomada")).toBeInTheDocument();
    await user.keyboard("abc{Enter}");
    drag([0.1, 0.1], [0.5, 0.5]);
    expect(useReview.getState().draft).toBeNull();
    expect(wrote).not.toHaveBeenCalled();
  });
});

describe("going in and out", () => {
  it("R goes in, and the chat is there with its draft in both", async () => {
    const { user, store } = await open();
    act(() => store.getState().setDraft("half a request"));
    (document.activeElement as HTMLElement | null)?.blur();
    await user.keyboard("r");
    await screen.findByRole("complementary", { name: "Review" });
    expect(field()).toHaveValue("");
    expect(screen.queryByRole("region", { name: "Timeline" })).toBeNull();
    await user.click(screen.getByRole("tab", { name: "Chat" }));
    expect(screen.getByRole("textbox", { name: "Request" })).toHaveValue("half a request");
    await user.click(screen.getByRole("button", { name: /^Edit/ }));
    expect(await screen.findByRole("region", { name: "Timeline" })).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Request" })).toBeVisible();
  });
});
