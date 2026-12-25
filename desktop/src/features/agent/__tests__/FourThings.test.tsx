import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it } from "vitest";
import film from "../../../../sample/film.json";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { useChatSetup } from "../../chat-setup/store";
import { isPictureTrack } from "../../timeline/editMath";
import { AgentPanel } from "../AgentPanel";
import { SENTENCES } from "../FourThings";

/** The sample film open: a project whose first clip is of its first file. */
async function setup(connected = true) {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const p = store.getState().project!;
  // Its tracks as the engine names them, and its sound beside its picture.
  const tracks = [{ ...p.sequence.tracks.find(isPictureTrack)!, id: "V1" }, { ...p.sequence.tracks.find((t) => !isPictureTrack(t))!, id: "A1" }];
  const clips = tracks.map((t) => ({ ...p.sequence.clips[0]!, id: `harbour-${t.id}`, trackId: t.id, assetId: film.first, start: 0, duration: film.frames }));
  store.setState({
    project: { ...p, media: [{ ...p.media[0]!, id: film.first }, ...p.media], sequence: { ...p.sequence, tracks, clips } },
    connection: connected ? { status: "connected", models: [], installed: { claude: true, codex: false } } : { status: "disconnected", models: [], installed: { claude: false, codex: false } },
  });
  store.getState().newChat();
  const view = render(
    <StoreContext.Provider value={store}>
      <AgentPanel />
    </StoreContext.Provider>,
  );
  return { store, view };
}
const row = (text: string) => screen.getByText((_, el) => el?.tagName === "SPAN" && !!el.textContent?.includes(text) && el.className === "").closest("li")!;
const isDone = (text: string) => within(row(text)).queryByLabelText("Done") !== null;

beforeEach(() => localStorage.clear());

describe("Four things to try, in the sample film", () => {
  it("knows the film by the file it comes with", async () => {
    const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", readFileSync("sample/Paper boat/media/harbour.mp4")));
    expect([...hash].map((b) => b.toString(16).padStart(2, "0")).join("")).toBe(film.first);
  });

  it("marks the first once the clip was made shorter by hand, and keeps the mark", async () => {
    const { store, view } = await setup();
    expect(isDone("Drag the end")).toBe(false);
    act(() => store.setState((s) => ({ project: { ...s.project!, sequence: { ...s.project!.sequence, clips: s.project!.sequence.clips.map((c) => ({ ...c, duration: film.frames - 30 })) } } })));
    expect(isDone("Drag the end")).toBe(true);
    view.unmount();
    await setup();
    expect(isDone("Drag the end")).toBe(true);
    expect(screen.getByText("1 done")).toBeInTheDocument();
  });

  it("sends a sentence that is clicked, leaves what is being written, and marks it once it changed the film", async () => {
    const { store } = await setup();
    let sent = "";
    store.setState({ send: async () => void (sent = store.getState().chats.find((c) => c.id === store.getState().activeChatId)!.draft) });
    act(() => store.getState().setDraft("My own idea"));
    fireEvent.click(screen.getByRole("button", { name: `“${SENTENCES[0]}”` }));
    expect(sent).toBe(SENTENCES[0]);
    expect(screen.getByRole("textbox", { name: "Request" })).toHaveValue("My own idea");
    const answer = (edits: number) =>
      act(() =>
        store.setState((s) => ({
          chats: s.chats.map((c) =>
            c.id === s.activeChatId
              ? {
                  ...c,
                  messages: [
                    { id: "q", role: "user" as const, text: SENTENCES[0]!, at: 1, references: [] },
                    { id: "a", role: "agent" as const, text: "", at: 2, references: [], activity: { status: "done" as const, steps: [], asks: [], edits } },
                  ],
                }
              : c,
          ),
        })),
      );
    answer(0);
    expect(isDone(SENTENCES[0]!)).toBe(false);
    answer(1);
    expect(isDone(SENTENCES[0]!)).toBe(true);
  });

  it("offers the setup while the sentences need it, instead of the other start", async () => {
    await setup(false);
    expect(screen.getByRole("button", { name: `“${SENTENCES[0]}”` })).toBeDisabled();
    expect(screen.queryByText("Say it, and it’s cut")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Set up the chat" }));
    expect(useChatSetup.getState().from).toEqual({});
  });

  it("isn't in any other film", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <AgentPanel />
      </StoreContext.Provider>,
    );
    expect(screen.queryByText("Four things to try")).toBeNull();
  });
});
