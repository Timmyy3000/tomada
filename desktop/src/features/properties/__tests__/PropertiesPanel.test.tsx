import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Project } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../PropertiesPanel";

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  return { store, user: userEvent.setup({ delay: null }) };
}

const clip = (store: Awaited<ReturnType<typeof setup>>["store"], id: string) => store.getState().project!.sequence.clips.find((c) => c.id === id)!;

// Shared checkout runs several suites at once; keep slow machines from timing out.
vi.setConfig({ testTimeout: 20_000 });

const open = (user: ReturnType<typeof userEvent.setup>, section: string) => user.click(screen.getByRole("button", { name: new RegExp(`^${section}`) }));

describe("Properties panel", () => {
  it("shows what is under the playhead when nothing is selected, to select it, and the film's settings", async () => {
    const { store, user } = await setup();
    act(() => store.getState().seek(400));
    expect(screen.getByRole("heading", { name: "Under the playhead" })).toBeInTheDocument();
    expect(screen.getByText("0:13.33, nothing selected")).toBeInTheDocument();
    // The interview's sound goes with its picture.
    expect(within(screen.getByRole("list", { name: "Under the playhead" })).getAllByRole("button").map((b) => b.textContent)).toEqual(["product.mp4Video", "interview-b.mp4Video", "warm-loop.m4aMusic"]);
    expect(screen.getByText("1920 × 1080")).toBeInTheDocument();
    expect(screen.getByText("30 fps")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "More for the film" }));
    await user.click(screen.getByRole("menuitem", { name: "Project settings" }));
    expect(store.getState().settings).toBe("project");
    await user.click(screen.getByRole("button", { name: /^interview-b/ }));
    expect(store.getState().selectedClipIds.sort()).toEqual(["c-interview", "c-interview-a"]);
  });

  it("extends the end by one frame through the store", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-beach"]));
    await open(user, "Time");
    await user.click(screen.getByRole("button", { name: "End +1 frame" }));
    await waitFor(() => expect(clip(store, "c-beach").duration).toBe(241), { timeout: 5000 });
    expect(screen.getByTestId("clip-duration")).toHaveTextContent("8.03 s");
    expect(store.getState().canUndo).toBe(true);
  });

  it("trims the end by one frame from the keyboard", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await open(user, "Time");
    expect(screen.getByRole("heading", { name: "product.mp4" })).toHaveClass("selectable");
    expect(screen.getByTestId("clip-duration").closest("dd")).toHaveClass("selectable");
    expect(screen.getByTestId("clip-duration")).toHaveTextContent("8.00 s");

    // product.mp4 uses its whole 8 s source, so +1 at the end is bounded; shorten first, then extend.
    await user.click(screen.getByRole("button", { name: "End −1 frame" }));
    await waitFor(() => expect(clip(store, "c-product").duration).toBe(239), { timeout: 5000 });
    expect(screen.getByTestId("clip-duration")).toHaveTextContent("7.97 s");
    await user.click(screen.getByRole("button", { name: "End +1 frame" }));
    await waitFor(() => expect(clip(store, "c-product").duration).toBe(240), { timeout: 5000 });
  });

  it("trims the start of a clip with source handle", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-beach"]));
    await open(user, "Time");
    await user.click(screen.getByRole("button", { name: "Start −1 frame" }));
    await waitFor(() => expect(clip(store, "c-beach").duration).toBe(241), { timeout: 5000 });
    expect(clip(store, "c-beach").start).toBe(719);
  });

  it("summarises several clips and shows asset usage", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-street", "c-beach"]));
    expect(screen.getByRole("heading", { name: "2 clips" })).toBeInTheDocument();
    expect(within(screen.getByRole("list", { name: "Selected" })).getAllByRole("button")).toHaveLength(2);
    await open(user, "Time");
    expect(screen.getByText("0:32.00")).toBeInTheDocument();
    expect(screen.getByText("Total span").nextElementSibling).toHaveTextContent("32.00 s");

    act(() => {
      store.getState().selectClips([]);
      store.getState().selectAsset("m-interview");
    });
    const uses = within(screen.getByRole("list", { name: "On the timeline" })).getAllByRole("button");
    expect(uses.map((b) => b.textContent)).toEqual(["V10:06.0"]);
    expect(screen.getByText("1280 × 720")).toBeInTheDocument();
  });

  it("treats a linked picture and sound selection as one clip", async () => {
    const { store } = await setup();
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    expect(screen.getByRole("heading", { name: "interview-b.mp4" })).toBeInTheDocument();
    expect(screen.getByText("Video, 0:06.0 to 0:24.0")).toHaveAttribute("title", "Video on V1 and its sound on A1, 0:06.00 to 0:24.00");
    act(() => store.getState().selectClips(["c-music"]));
    expect(screen.getByText(/^Music, /)).toHaveAttribute("title", expect.stringMatching(/^Music on A\d, /));
  });

  it("trims a linked picture and sound together", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    await open(user, "Time");
    const before = [clip(store, "c-interview").duration, clip(store, "c-interview-a").duration];
    await user.click(screen.getByRole("button", { name: "End −1 frame" }));
    await waitFor(() => expect(clip(store, "c-interview").duration).toBe(before[0]! - 1), { timeout: 5000 });
    expect(clip(store, "c-interview-a").duration).toBe(before[1]! - 1);
    await act(() => store.getState().undo());
    expect(clip(store, "c-interview").duration).toBe(before[0]);
    expect(clip(store, "c-interview-a").duration).toBe(before[1]);
  });

  it("holds a linked pair when either track is locked", async () => {
    const { store, user } = await setup();
    await act(() => store.getState().edit({ type: "track", trackId: "t-a1", patch: { locked: true } }, "Locked A1"));
    act(() => store.getState().selectClips(["c-interview", "c-interview-a"]));
    await open(user, "Time");
    expect(screen.getByRole("button", { name: "End −1 frame" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Unlock" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "End −1 frame" })).toBeEnabled());
  });

  it("keeps the section one is in when an effect comes from elsewhere, and opens Effects for a key of one", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await open(user, "Time");
    await act(async () => void (await store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id: "b1", effect: "blur", radius: 5 } }, "Blur")));
    expect(screen.getByRole("button", { name: "End +1 frame" })).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Blur radius in pixels" })).toBeNull();
    const target = { property: "effect", effect: "b1", param: "radius" } as const;
    await act(async () => void (await store.getState().edit({ type: "keyframe", clipId: "c-product", target, at: 0, set: { value: 5, ease: "linear" } }, "Key")));
    act(() => store.getState().selectKey({ clipId: "c-product", target, at: 0 }));
    expect(screen.getByRole("textbox", { name: "Blur radius in pixels" })).toBeInTheDocument();
  });

  it("opens one section at a time, saves what was typed in the one that closes, and leaves the next clip's open", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await act(async () => void (await store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id: "b1", effect: "blur", radius: 5 } }, "Blur")));
    await open(user, "Effects");
    const radius = screen.getByRole("textbox", { name: "Blur radius in pixels" });
    await user.clear(radius);
    await user.type(radius, "9");
    await open(user, "Time");
    expect(screen.queryByRole("textbox", { name: "Blur radius in pixels" })).toBeNull();
    await waitFor(() => expect(clip(store, "c-product").effects?.[0]?.radius).toBe(9));
    expect(screen.getByRole("button", { name: /^Time/ })).toHaveFocus();
    act(() => store.getState().selectClips(["c-beach"]));
    expect(screen.getByRole("button", { name: "End +1 frame" })).toBeInTheDocument();
  });
});

describe("a number that counts", () => {
  async function counting(locked = false) {
    const client = new FixtureClient();
    const project = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
    const count = { before: "", after: " views", from: 0, to: 10_000, takes: 60, decimals: 0, separator: "comma" as const };
    project.sequence.layers = [{ id: "n", kind: "text", words: "10,000 views", count, start: 30, end: 150, x: 960, y: 600, size: 90, color: "#ffffff", opacity: 100, ...(locked ? { locked: true } : {}) }];
    const store = createEditorStore(client);
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <PropertiesPanel />
      </StoreContext.Provider>,
    );
    act(() => store.getState().selectLayers(["n"]));
    return { store, user: userEvent.setup({ delay: null }), layer: () => store.getState().project!.sequence.layers![0]! };
  }

  it("shows the words around it, and from where to where, never the engine's own text", async () => {
    const { user } = await counting();
    expect(screen.getByRole("heading", { name: "10,000 views" })).toBeInTheDocument();
    expect(screen.getByText(/^Number, /)).toBeInTheDocument();
    expect(screen.getByLabelText("Words after the number")).toHaveValue(" views");
    expect(screen.queryByRole("textbox", { name: "Words" })).toBeNull();
    expect(screen.getByLabelText("To")).toHaveValue("10000");
    await open(user, "Counts");
    expect(screen.getByRole("button", { name: /^Counts/ })).toHaveTextContent("0 to 10,000 in 2 s");
    expect(document.body.textContent).not.toContain("{number}");
  });

  it("keeps a line break beside the number, and takes a new one", async () => {
    const { user, layer } = await counting();
    const before = screen.getByLabelText("Words before the number");
    await user.type(before, "Sales{Shift>}{Enter}{/Shift}{Enter}");
    await waitFor(() => expect(layer().words).toBe("Sales\n10,000 views"));
    const again = screen.getByLabelText<HTMLTextAreaElement>("Words before the number");
    expect(again).toHaveValue("Sales\n");
    await user.click(again);
    await user.type(again, "All {Enter}", { initialSelectionStart: 0, initialSelectionEnd: 0 });
    await waitFor(() => expect(layer().words).toBe("All Sales\n10,000 views"));
  });

  it("takes each of them by hand, as one undo each", async () => {
    const { store, user, layer } = await counting();
    const type = async (label: string, text: string) => {
      await user.clear(screen.getByLabelText(label));
      await user.type(screen.getByLabelText(label), `${text}{Enter}`);
    };
    await type("To", "2500");
    await waitFor(() => expect(layer().words).toBe("2,500 views"));
    await type("To", "49.99");
    await waitFor(() => expect(layer().count!.to).toBe(49.99));
    await type("To", "2,500");
    await waitFor(() => expect(layer().count!.to).toBe(2500));
    await type("Takes in seconds", "1,5");
    await waitFor(() => expect(layer().count!.takes).toBe(45));
    await type("Words before the number", "$");
    await waitFor(() => expect(layer().words).toBe("$2,500 views"));
    // Nothing after it is as good as something.
    await user.clear(screen.getByLabelText("Words after the number"));
    await user.tab();
    await waitFor(() => expect(layer().words).toBe("$2,500"));
    await user.click(screen.getByRole("button", { name: /^Thousands/ }));
    await user.click(screen.getByRole("option", { name: "10.000" }));
    await waitFor(() => expect(layer().words).toBe("$2.500"));
    await act(async () => void (await store.getState().undo()));
    expect(layer().words).toBe("$2,500");
    // It can't take longer than it is on.
    await type("Takes in seconds", "9");
    expect(screen.getByText(/^Takes goes from 0\.03\d* to 4\.$/)).toBeInTheDocument();
  });

  it("can't be changed while it is locked", async () => {
    await counting(true);
    for (const label of ["Words before the number", "From", "To", "Takes in seconds", "Decimals"]) expect(screen.getByLabelText(label)).toBeDisabled();
    expect(screen.queryByRole("button", { name: /^Thousands/ })).toBeNull();
  });
});

it("says that a colour in keys is animated, and has no field for the one that isn't seen", async () => {
  const client = new FixtureClient();
  const project = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
  const text = { kind: "text" as const, start: 30, end: 150, x: 960, y: 600, size: 90, color: "#ffffff", opacity: 100 };
  project.sequence.layers = [{ ...text, id: "still", words: "one" }, { ...text, id: "moves", words: "two", colors: ["#ff0000", "#ffffff"], keys: { color: [30, 90] } }];
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  act(() => store.getState().selectLayers(["still"]));
  expect(screen.getByText("Colour")).toBeInTheDocument();
  expect(screen.getByLabelText("Pick a colour")).toBeEnabled();
  act(() => store.getState().selectLayers(["moves"]));
  expect(screen.getByText("Colour")).toBeInTheDocument();
  expect(screen.getByText("Red, then white")).toBeInTheDocument();
  expect(screen.queryByLabelText("Pick a colour")).toBeNull();
});

it("switches a text between all at once and word by word, and lists when each word is there", async () => {
  const client = new FixtureClient();
  const project = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
  project.sequence.layers = [{ id: "l", kind: "text", words: "one two three", start: 30, end: 150, x: 960, y: 600, size: 90, color: "#ffffff", opacity: 100 }];
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  act(() => store.getState().selectLayers(["l"]));
  const user = userEvent.setup({ delay: null });
  const times = () => store.getState().project!.sequence.layers![0]!.arrives;
  expect(screen.getByRole("radio", { name: "All at once" })).toBeChecked();
  expect(screen.queryByRole("list", { name: "Words" })).toBeNull();
  await user.click(screen.getByRole("radio", { name: "Word by word" }));
  await waitFor(() => expect(times()).toEqual([0, 12, 24]));
  const rows = within(screen.getByRole("list", { name: "Words" })).getAllByRole("button");
  expect(rows.map((r) => r.textContent)).toEqual(["one0:01.00", "two0:01.40", "three0:01.80"]);
  await user.click(rows[2]!);
  expect(store.getState().frame).toBe(54);
  await user.click(screen.getByRole("radio", { name: "All at once" }));
  await waitFor(() => expect(times()).toBeUndefined());
});
