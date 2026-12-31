import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Project } from "../../../domain/types";
import { App } from "../../../app/App";
import { createEditorStore, StoreContext } from "../../../state/store";
import { FloatingPreview } from "../FloatingPreview";
import { addEdit, ago, editAt, forgetEdits, useEdits } from "../edits";
import { usePreview } from "../store";

/** The app with the floating preview open, and an agent that moves a clip of its film. */
async function watching() {
  const client = new FixtureClient();
  let dirty = false;
  Object.assign(client, { changedElsewhere: async () => dirty && !(dirty = false), broughtBy: () => [{ revision: 1, author: "claude-code" }] });
  render(<App client={client} />);
  fireEvent.click(await screen.findByRole("button", { name: "Continue" }));
  const page = document.body.appendChild(document.createElement("iframe")).contentWindow!;
  await screen.findByRole("button", { name: "Floating preview" });
  act(() => usePreview.setState({ small: { window: page, place: async () => ({ x: 0, y: 0, width: 480, height: 270 }), setPlace: async () => {}, fullScreen() {}, close() {} } }));
  const small = within(page.document.body);
  const slider = await small.findByRole<HTMLInputElement>("slider", { name: "Playhead" });
  /** The clip from 0:24 on is a second later. */
  const agent = () =>
    act(async () => {
      const film = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
      film.sequence = structuredClone(film.sequence);
      film.sequence.clips.find((c) => c.id === "c-beach")!.start += 30;
      dirty = true;
      window.dispatchEvent(new Event("focus"));
      await new Promise((r) => setTimeout(r, 20));
    });
  return { page, small, slider, agent, client, marks: () => page.document.querySelectorAll(".mark"), to: (f: number) => fireEvent.change(slider, { target: { value: String(f) } }) };
}

describe("what an agent changed, in the floating preview", () => {
  beforeEach(() => void vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null));
  afterEach(() => {
    act(() => (usePreview.setState({ small: null }), forgetEdits()));
    vi.restoreAllMocks();
  });

  it("is said and marked; View goes there, and Back to where the film was", async () => {
    const { small, slider, agent, marks, to } = await watching();
    to(270);
    expect(marks()).toHaveLength(0);
    await agent();
    expect(await small.findByText(/^New edit at 0:2\d$/)).toBeInTheDocument();
    // The film stays where it is.
    expect(slider).toHaveValue("270");
    expect(marks()).toHaveLength(1);
    expect(marks()[0]).toHaveAttribute("data-new");
    fireEvent.click(small.getByRole("button", { name: "View" }));
    expect(small.getByText("This is the new edit")).toBeInTheDocument();
    expect(Number(slider.value)).toBe(useEdits.getState().list[0]!.from);
    fireEvent.click(small.getByRole("button", { name: "Back to 0:09" }));
    expect(slider).toHaveValue("270");
    expect(small.queryByText(/new edit/i)).toBeNull();
    // Its mark stays, no longer as the new one.
    expect(marks()).toHaveLength(1);
    expect(marks()[0]).not.toHaveAttribute("data-new");
  });

  it("forgets them when another film takes the place of this one", async () => {
    const { small, agent, marks, client } = await watching();
    await agent();
    await small.findByText(/^New edit at/);
    Object.assign(client, { filmsAt: () => 1 });
    await act(async () => {
      window.dispatchEvent(new Event("focus"));
      await new Promise((r) => setTimeout(r, 40));
    });
    expect(marks()).toHaveLength(0);
    expect(small.queryByText(/^New edit at/)).toBeNull();
  });

  it("nor does one that was still to be shown while the film played come after it", async () => {
    const { small, agent, marks, client } = await watching();
    let later: () => void = () => {};
    vi.stubGlobal("requestIdleCallback", (f: () => void) => ((later = f), 1));
    fireEvent.click(small.getByRole("button", { name: "Play" }));
    await agent();
    expect(marks()).toHaveLength(0);
    Object.assign(client, { filmsAt: () => 1 });
    await act(async () => {
      window.dispatchEvent(new Event("focus"));
      await new Promise((r) => setTimeout(r, 40));
    });
    act(() => later());
    vi.unstubAllGlobals();
    expect(marks()).toHaveLength(0);
  });

  it("is no longer said once the film has come to it, nor when it was there already", async () => {
    const { small, agent, marks, to } = await watching();
    await agent();
    await small.findByText(/^New edit at/);
    to(useEdits.getState().list[0]!.from + 40);
    expect(small.queryByText(/^New edit at/)).toBeNull();
    await agent();
    await waitFor(() => expect(marks()).toHaveLength(2));
    expect(small.queryByText(/^New edit at/)).toBeNull();
  });

  it("says that the agent of the chat works, not where, and lets a new edit go first", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    const page = document.body.appendChild(document.createElement("iframe")).contentWindow!;
    usePreview.setState({ small: { window: page, place: async () => ({ x: 0, y: 0, width: 480, height: 270 }), setPlace: async () => {}, fullScreen() {}, close() {} } });
    render(
      <StoreContext.Provider value={store}>
        <FloatingPreview />
      </StoreContext.Provider>,
    );
    const small = within(page.document.body);
    await small.findByRole("main");
    const work = (status: "working" | "done") =>
      act(() => store.setState((s) => ({ chats: s.chats.map((c) => ({ ...c, messages: [{ id: "m", role: "agent", text: "", at: 0, references: [], activity: { status, steps: [], asks: [], edits: 0 } }] })) })));
    expect(small.queryByText("The agent is working")).toBeNull();
    work("working");
    expect(small.getByText("The agent is working")).toBeInTheDocument();
    act(() => addEdit({ from: 300, to: 360, says: "Claude moved it" }, 0));
    expect(small.getByText("New edit at 0:10")).toBeInTheDocument();
    expect(small.queryByText("The agent is working")).toBeNull();
    fireEvent.click(small.getByRole("button", { name: "View" }));
    fireEvent.click(small.getByRole("button", { name: "Back to 0:00" }));
    expect(small.getByText("The agent is working")).toBeInTheDocument();
    work("done");
    expect(small.queryByText("The agent is working")).toBeNull();
  });

  it("finds the newest at a place, and says when it was", () => {
    const e = (n: number, from: number, to: number) => ({ n, from, to, says: "", at: 0 });
    const list = [e(1, 10, 50), e(2, 40, 60), e(3, 100, 101)];
    expect(editAt(list, 45, 0)?.n).toBe(2);
    expect(editAt(list, 12, 0)?.n).toBe(1);
    expect(editAt(list, 98, 3)?.n).toBe(3);
    expect(editAt(list, 80, 3)).toBeUndefined();
    expect([0, 61_000, 240_000, 7_300_000].map(ago)).toEqual(["just now", "1 minute ago", "4 minutes ago", "2 hours ago"]);
  });
});
