import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { audioChanged, captionTrack } from "../../../domain/captions";
import { createEditorStore, StoreContext } from "../../../state/store";
import { TextPanel } from "../TextPanel";

vi.setConfig({ testTimeout: 20_000 });

async function setup(client = new FixtureClient({ transcribeTick: 5, modelInstalled: true })) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  act(() => store.getState().setRailTool("text"));
  const view = render(
    <StoreContext.Provider value={store}>
      <TextPanel />
    </StoreContext.Provider>,
  );
  return { store, client, view, user: userEvent.setup({ delay: null }) };
}
type Store = Awaited<ReturnType<typeof setup>>["store"];
const cues = (store: Store) => store.getState().project!.sequence.captions?.cues ?? [];
const pick = async (user: ReturnType<typeof userEvent.setup>, field: string, option: string) => {
  await user.click(screen.getByRole("button", { name: new RegExp(`^${field}`) }));
  await user.click(screen.getByRole("option", { name: option }));
};
/** Through setup to a finished transcription of A1. */
const generate = async (user: ReturnType<typeof userEvent.setup>) => {
  await user.click(screen.getByRole("button", { name: /Auto captions/ }));
  await pick(user, "Audio source", "A1 · Audio");
  await user.click(screen.getByRole("button", { name: "Generate captions" }));
};

describe("Text → Captions: from nothing to captions (18G, 18B, 18H)", () => {
  it("starts empty with Auto captions and Import SRT, Captions selected beside Titles", async () => {
    await setup();
    expect(screen.getByRole("tab", { name: "Captions" })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tab", { name: "Titles" })).toHaveAttribute("aria-selected", "false");
    expect(screen.getByRole("heading", { name: "No transcript yet" })).toBeInTheDocument();
    expect(screen.getByText("Generate captions on this device or import an SRT file.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Auto captions/ })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Import SRT" })).toBeEnabled();
  });

  it("keeps Auto captions off without audio, and says why; Import SRT stays", async () => {
    const { store } = await setup();
    await act(() => store.getState().edit({ type: "delete", clipIds: ["c-interview-a", "c-music"] }, "x"));
    expect(screen.getByRole("button", { name: /Auto captions/ })).toBeDisabled();
    expect(screen.getByText("Add audio to generate captions.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Import SRT" })).toBeEnabled();
  });

  it("asks which audio when there are several, and defaults to the selected one", async () => {
    const { store, user, view } = await setup();
    await user.click(screen.getByRole("button", { name: /Auto captions/ }));
    expect(screen.getByRole("button", { name: /^Audio source/ })).toHaveTextContent("Choose audio");
    expect(screen.getByRole("button", { name: "Generate captions" })).toBeDisabled();
    // The language list waits for the device check, which can be slow on CI.
    await user.click(await screen.findByRole("button", { name: /^Spoken language/ }));
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["Detect automatically", "English", "Spanish", "French", "German", "Portuguese"]);
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    view.unmount();
    act(() => store.getState().selectClips(["c-interview-a"]));
    render(
      <StoreContext.Provider value={store}>
        <TextPanel />
      </StoreContext.Provider>,
    );
    await user.click(screen.getByRole("button", { name: /Auto captions/ }));
    expect(screen.getByRole("button", { name: /^Audio source/ })).toHaveTextContent("A1 · Audio");
    expect(screen.getByRole("button", { name: /^Audio source/ }).textContent).toContain("A1\u2002·\u2002Audio");
    expect(screen.getByRole("button", { name: "Generate captions" })).toBeEnabled();
  });

  it("tells the model's size before downloading it, shows the bytes, and can cancel", async () => {
    const { user } = await setup(new FixtureClient({ transcribeTick: 20 }));
    await user.click(screen.getByRole("button", { name: /Auto captions/ }));
    expect(await screen.findByText("Captions are made on this device with a speech model of 148 MB. Your audio stays here.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Generate captions" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Download model" }));
    await waitFor(() => expect(screen.getByText(/of 148 MB$/)).toBeInTheDocument());
    expect(screen.getByRole("progressbar", { name: "Downloading the speech model" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.getByRole("button", { name: "Download model" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Download model" }));
    expect(await screen.findByRole("button", { name: "Generate captions" }, { timeout: 3000 })).toBeInTheDocument();
  });

  it("shows the stage, then the floored percent of audio processed, then the transcript; one undo takes it back", async () => {
    const { store, user } = await setup();
    const seen = new Set<string>();
    const percents: number[] = [];
    const unsub = store.subscribe((s) => {
      const p = s.captionJob?.progress;
      if (p?.phase) seen.add(p.phase);
      if (p?.phase === "transcribing" && p.total) percents.push(Math.floor(((p.processed ?? 0) / p.total) * 100));
    });
    await generate(user);
    expect(screen.getByRole("progressbar", { name: "Transcribing" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Cancel" })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole("heading", { name: "Transcript" })).toBeInTheDocument());
    unsub();
    expect([...seen]).toEqual(["preparing", "loading", "transcribing", "finalizing"]);
    expect(percents).toEqual([0, 12, 25, 37, 50, 62, 75, 87, 100]);
    expect(cues(store).map((c) => c.text)).toEqual(["We started with a sketch.", "Then we made a sample.", "This is our first poor.", "Let it steep for a minute.", "Now taste the difference."]);
    expect(store.getState().project!.sequence.captions!.source?.trackId).toBe("t-a1");
    expect(store.getState().toast?.text).toBe("Made 5 captions from A1 · Audio");
    await act(() => store.getState().undo());
    expect(store.getState().project!.sequence.captions).toBeUndefined();
  });

  it("reads 62% for 0:20 of 0:32, from audio processed, never the clock", async () => {
    const { store } = await setup();
    act(() => store.setState({ captionJob: { trackId: "t-a1", language: "auto", status: "running", progress: { phase: "transcribing", processed: 20.9, total: 32 } } }));
    const bar = screen.getByRole("progressbar", { name: "Transcribing" });
    expect(bar).toHaveAttribute("aria-valuenow", "65");
    act(() => store.setState({ captionJob: { trackId: "t-a1", language: "auto", status: "running", progress: { phase: "transcribing", processed: 20, total: 32 } } }));
    expect(screen.getByText("62%")).toBeInTheDocument();
    expect(screen.getByText("0:20 of 0:32")).toBeInTheDocument();
    act(() => store.setState({ captionJob: { trackId: "t-a1", language: "auto", status: "running", progress: { phase: "loading" } } }));
    expect(screen.getByRole("heading", { name: "Loading speech model…" })).toBeInTheDocument();
    expect(screen.queryByText(/%$/)).toBeNull();
    expect(screen.getByRole("progressbar", { name: "Transcribing" })).not.toHaveAttribute("aria-valuenow");
  });

  it("keeps the job when the panel closes, and shows it again on reopening; Cancel leaves the old captions", async () => {
    const { store, user, view } = await setup(new FixtureClient({ transcribeTick: 40, modelInstalled: true }));
    const old = captionTrack([{ id: "k", start: 0, end: 30, text: "Kept" }]);
    await act(() => store.getState().edit({ type: "setCaptions", captions: old }, "x"));
    await user.click(screen.getByRole("button", { name: "Caption options" }));
    await user.click(screen.getByRole("menuitem", { name: "Generate captions again" }));
    await pick(user, "Audio source", "A1 · Audio");
    await user.click(screen.getByRole("button", { name: "Generate captions" }));
    await user.click(screen.getByRole("button", { name: "Replace" }));
    expect(store.getState().captionJob?.status).toBe("running");
    view.unmount();
    render(
      <StoreContext.Provider value={store}>
        <TextPanel />
      </StoreContext.Provider>,
    );
    expect(screen.getByRole("progressbar", { name: "Transcribing" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(store.getState().captionJob).toBeNull();
    await new Promise((r) => setTimeout(r, 300));
    expect(cues(store).map((c) => c.text)).toEqual(["Kept"]);
  });
});

describe("Text → Captions: when it doesn't work (18I, failure, replace)", () => {
  it("says no speech was detected, and offers another audio source or an SRT", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("button", { name: /Auto captions/ }));
    await pick(user, "Audio source", "A2 · Music");
    await user.click(screen.getByRole("button", { name: "Generate captions" }));
    expect(await screen.findByRole("heading", { name: "No speech detected" })).toBeInTheDocument();
    expect(screen.getByText("Try another audio source or import an SRT file.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Import SRT" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "Choose audio" }));
    expect(screen.getByRole("button", { name: "Generate captions" })).toBeInTheDocument();
  });

  it("keeps the input on failure and tries again with it", async () => {
    const client = new FixtureClient({ transcribeTick: 5, modelInstalled: true });
    const real = client.transcribe.bind(client);
    const spy = vi.spyOn(client, "transcribe").mockRejectedValueOnce(new Error("The speech model stopped."));
    const { store, user } = await setup(client);
    await generate(user);
    expect(await screen.findByRole("heading", { name: "Couldn’t transcribe this audio." })).toBeInTheDocument();
    expect(screen.getByText("The speech model stopped.")).toBeInTheDocument();
    spy.mockImplementation(real);
    await user.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(cues(store)).toHaveLength(5));
    expect(spy).toHaveBeenLastCalledWith("p-walkthrough", { trackId: "t-a1", language: "auto" }, expect.anything());
  });

  it("asks before replacing captions; Cancel keeps them", async () => {
    const { store, user } = await setup();
    await act(() => store.getState().edit({ type: "setCaptions", captions: captionTrack([{ id: "k", start: 0, end: 30, text: "Corrected" }]) }, "x"));
    await user.click(screen.getByRole("button", { name: "Caption options" }));
    await user.click(screen.getByRole("menuitem", { name: "Generate captions again" }));
    await pick(user, "Audio source", "A1 · Audio");
    await user.click(screen.getByRole("button", { name: "Generate captions" }));
    expect(screen.getByRole("heading", { name: "Replace existing captions?" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(store.getState().captionJob).toBeNull();
    expect(cues(store).map((c) => c.text)).toEqual(["Corrected"]);
  });

  it("is unavailable with the reason where the client can't transcribe", async () => {
    const client = new FixtureClient();
    const real = client.unsupported.bind(client);
    vi.spyOn(client, "unsupported").mockImplementation((cap) => (cap === "transcribe" ? "Auto captions are coming later. For now, import an SRT file or ask the agent to add captions." : real(cap)));
    await setup(client);
    expect(screen.getByRole("button", { name: /Auto captions/ })).toBeDisabled();
    expect(screen.getByText("Auto captions are coming later. For now, import an SRT file or ask the agent to add captions.")).toBeInTheDocument();
  });
});

describe("Text → Captions: SRT import (18, core 3)", () => {
  const upload = (text: string, name = "interview.srt") => {
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    const file = new File([text], name, { type: "application/x-subrip" });
    fireEvent.change(input, { target: { files: [file] } });
  };

  it("imports cues as one undoable edit", async () => {
    const { store } = await setup();
    upload("1\n00:00:04,000 --> 00:00:07,500\nWe started with a sketch.\n\n2\n00:00:08,000 --> 00:00:11,000\nThen we made a sample.\n");
    await waitFor(() => expect(cues(store).map((c) => [c.start, c.end, c.text])).toEqual([[120, 225, "We started with a sketch."], [240, 330, "Then we made a sample."]]));
    expect(store.getState().toast?.text).toBe("Imported 2 captions from interview.srt");
    expect(screen.getByRole("heading", { name: "Transcript" })).toBeInTheDocument();
  });

  it("keeps the captions hidden when a file replaces them (review)", async () => {
    const { store, user } = await setup();
    await act(() => store.getState().edit({ type: "setCaptions", captions: { ...captionTrack([{ id: "k", start: 0, end: 30, text: "Kept" }]), hidden: true } }, "x"));
    upload("1\n00:00:04,000 --> 00:00:07,500\nNew.\n");
    await user.click(await screen.findByRole("button", { name: "Replace" }));
    await waitFor(() => expect(cues(store).map((c) => c.text)).toEqual(["New."]));
    expect(store.getState().project!.sequence.captions!.hidden).toBe(true);
  });

  it("refuses an invalid file with the first affected cue and why, changing nothing", async () => {
    const { store } = await setup();
    upload("1\n00:00:01,000 --> 00:00:02,000\nA\n\n2\n00:00:01,500 --> 00:00:03,000\nB\n");
    expect(await screen.findByRole("alert")).toHaveTextContent("Couldn’t import captions.Caption 2: It overlaps the caption before it.");
    expect(store.getState().project!.sequence.captions).toBeUndefined();
  });
});

describe("Text → Captions: the transcript (18C, 18D)", () => {
  const withCaptions = async () => {
    const s = await setup();
    await act(() =>
      s.store.getState().edit(
        {
          type: "setCaptions",
          captions: captionTrack([
            { id: "a", start: 120, end: 240, text: "We started with a sketch." },
            { id: "b", start: 360, end: 480, text: "This is our first poor.", heard: "This is our first poor." },
            { id: "c", start: 480, end: 600, text: "Let it steep for a minute." },
          ]),
        },
        "x",
      ),
    );
    return s;
  };

  it("selects a line and moves the playhead to its start", async () => {
    const { store, user } = await withCaptions();
    await user.click(screen.getByRole("button", { name: "0:12, This is our first poor." }));
    expect(store.getState().selectedCueId).toBe("b");
    expect(store.getState().frame).toBe(360);
    expect(screen.getByRole("button", { name: "0:12, This is our first poor." }).closest("li")).toHaveAttribute("data-selected");
  });

  it("corrects text with Enter, Escape cancels, and the times stay", async () => {
    const { store, user } = await withCaptions();
    const line = screen.getByRole("button", { name: "0:12, This is our first poor." });
    line.focus();
    await user.keyboard("{Enter}");
    const field = screen.getByRole("textbox", { name: "Caption at 0:12" });
    expect(field).toHaveFocus();
    await user.clear(field);
    await user.type(field, "Nope{Escape}");
    expect(cues(store)[1]!.text).toBe("This is our first poor.");
    await user.dblClick(screen.getByRole("button", { name: "0:12, This is our first poor." }));
    const again = screen.getByRole("textbox", { name: "Caption at 0:12" });
    await user.clear(again);
    await user.type(again, "This is our first{Shift>}{Enter}{/Shift}pour.{Enter}");
    expect(cues(store)[1]).toEqual({ id: "b", start: 360, end: 480, text: "This is our first\npour.", heard: "This is our first poor." });
    expect(store.getState().toast?.text).toBe("Corrected the caption at 0:12");
  });

  it("filters lines by search", async () => {
    const { user } = await withCaptions();
    await user.click(screen.getByRole("button", { name: "Search the transcript" }));
    await user.type(screen.getByRole("searchbox", { name: "Search the transcript" }), "steep");
    expect(within(screen.getByRole("list", { name: "Captions" })).getAllByRole("listitem")).toHaveLength(1);
    await user.clear(screen.getByRole("searchbox", { name: "Search the transcript" }));
    await user.type(screen.getByRole("searchbox", { name: "Search the transcript" }), "zebra");
    expect(screen.getByText("No lines match “zebra”.")).toBeInTheDocument();
  });

  it("says the audio changed when it was edited while it was being transcribed (review)", async () => {
    const { store, user } = await setup(new FixtureClient({ transcribeTick: 40, modelInstalled: true }));
    await generate(user);
    expect(store.getState().captionJob?.status).toBe("running");
    await act(() => store.getState().edit({ type: "trim", clipId: "c-interview-a", edge: "end", delta: -30 }, "x"));
    await waitFor(() => expect(cues(store)).toHaveLength(5), { timeout: 5000 });
    expect(audioChanged(store.getState().project!.sequence)).toBe(true);
    expect(screen.getByText("Audio changed. Generate captions again.")).toBeInTheDocument();
  });

  it("leaves a locked track alone: no generating or importing over it, with the reason (review)", async () => {
    const { store, user } = await withCaptions();
    await act(() => store.getState().edit({ type: "captionTrack", patch: { locked: true } }, "x"));
    await user.click(screen.getByRole("button", { name: "Caption options" }));
    for (const name of ["Generate captions again", "Import SRT"]) {
      expect(screen.getByRole("menuitem", { name })).toBeDisabled();
      expect(screen.getByRole("menuitem", { name })).toHaveAttribute("title", "The captions track is locked.");
    }
    await act(() => store.getState().generateCaptions("t-a1", "en"));
    expect(store.getState().captionJob).toBeNull();
    expect(store.getState().toast?.text).toBe("The captions track is locked.");
    expect(cues(store).map((c) => c.id)).toEqual(["a", "b", "c"]);
  });

  it("ignores Enter that confirms an IME composition (review)", async () => {
    const { store, user } = await withCaptions();
    await user.dblClick(screen.getByRole("button", { name: "0:12, This is our first poor." }));
    const field = screen.getByRole("textbox", { name: "Caption at 0:12" });
    fireEvent.change(field, { target: { value: "ポア" } });
    fireEvent.keyDown(field, { key: "Enter", keyCode: 229 });
    fireEvent.keyDown(field, { key: "Enter", isComposing: true });
    await new Promise((r) => setTimeout(r, 50));
    expect(field).toBeInTheDocument();
    expect(cues(store)[1]!.text).toBe("This is our first poor.");
    fireEvent.keyDown(field, { key: "Enter" });
    await waitFor(() => expect(cues(store)[1]!.text).toBe("ポア"));
  });

  it("says when the audio the captions came from has changed", async () => {
    const { store, user } = await setup();
    await generate(user);
    await waitFor(() => expect(cues(store)).toHaveLength(5));
    expect(screen.queryByText("Audio changed. Generate captions again.")).toBeNull();
    await act(() => store.getState().edit({ type: "trim", clipId: "c-interview-a", edge: "end", delta: -30 }, "x"));
    expect(screen.getByText("Audio changed. Generate captions again.")).toBeInTheDocument();
  });
});
