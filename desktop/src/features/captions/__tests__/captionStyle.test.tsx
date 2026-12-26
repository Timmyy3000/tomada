import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { Capability } from "../../../adapter/client";
import { CAPTION_FONT } from "../../../adapter/engine/mapping";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { captionTrack, DEFAULT_CAPTION_STYLE } from "../../../domain/captions";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../../properties/PropertiesPanel";

async function setup(locked = false, client: FixtureClient = new FixtureClient()) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  const track = captionTrack([
    { id: "q1", start: 240, end: 360, text: "Then we made a sample." },
    { id: "q2", start: 360, end: 480, text: "This is our first pour." },
  ]);
  await act(() => store.getState().edit({ type: "setCaptions", captions: { ...track, locked } }, "x"));
  act(() => store.getState().selectClips(["c-interview-a"]));
  act(() => store.getState().selectCue("q2"));
  render(
    <StoreContext.Provider value={store}>
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  const user = userEvent.setup({ delay: null });
  const pick = async (field: string, option: string) => {
    await user.click(screen.getByRole("button", { name: new RegExp(`^${field}`) }));
    await user.click(screen.getByRole("option", { name: option }));
  };
  return { store, user, pick, captions: () => store.getState().project!.sequence.captions! };
}

const size = () => screen.getByRole("textbox", { name: "Size in pixels" });

describe("Properties → Caption style (18F)", () => {
  it("shows the style of all captions for a selected cue, which takes over from a clip", async () => {
    const { store } = await setup();
    expect(store.getState().selectedClipIds).toEqual([]);
    expect(screen.getByRole("heading", { name: "Caption 2 of 2" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "All captions" })).toHaveAttribute("aria-checked", "true");
    expect(screen.getByRole("button", { name: /^Font/ })).toHaveTextContent("DM Sans");
    expect(screen.getByRole("button", { name: /^Weight/ })).toHaveTextContent("Semibold");
    expect(size()).toHaveValue("72");
    expect(screen.getByRole("button", { name: /^Position/ })).toHaveTextContent("Bottom");
    expect(screen.getByRole("button", { name: /^Behind it/ })).toHaveTextContent("Nothing");
    expect(screen.getByRole("button", { name: "Reset style of all captions" })).toBeDisabled();
  });

  it("shows the spoken word as chosen, with its colour, and a place the chat gave until another is chosen", async () => {
    const { user, pick, captions, store } = await setup();
    expect(screen.queryByLabelText(/Colour of the spoken word/)).toBeNull();
    await pick("Spoken word", "Box");
    expect(captions().style.look).toBe("box");
    const colour = screen.getByLabelText(/Colour of the box/);
    expect(colour).toHaveValue("FFD60A");
    await user.clear(colour);
    await user.type(colour, "ff8800{Enter}");
    expect(captions().style.highlight).toBe("#ff8800");
    await pick("Spoken word", "Off");
    expect(screen.queryByLabelText(/Colour of the box/)).toBeNull();

    await act(async () => void (await store.getState().edit({ type: "captionStyle", patch: { position: { x: 960, y: 800 } } }, "Moved", "Move")));
    expect(screen.getByRole("button", { name: /^Position/ })).toHaveTextContent("Custom");
    await pick("Position", "Top");
    expect(captions().style.position).toBe("top");
    expect(screen.getByRole("button", { name: /^Position/ })).toHaveTextContent("Top");
  });

  it("changes all captions or only this one, and each Reset clears only its scope", async () => {
    const { user, pick, captions } = await setup();
    await user.clear(size());
    await user.type(size(), "64{Enter}");
    await waitFor(() => expect(captions().style.size).toBe(64));
    await user.click(screen.getByRole("radio", { name: "Only this one" }));
    await pick("Position", "Top");
    expect(captions().cues[1]!.style).toEqual({ position: "top" });
    expect(captions().style.position).toBe("bottom");
    expect(size()).toHaveValue("64");
    await user.click(screen.getByRole("button", { name: "Reset style of the caption at 0:12" }));
    expect(captions().cues[1]!.style).toBeUndefined();
    expect(captions().style.size).toBe(64);
    await user.click(screen.getByRole("radio", { name: "All captions" }));
    await user.click(screen.getByRole("button", { name: "Reset style of all captions" }));
    expect(captions().style).toEqual(DEFAULT_CAPTION_STYLE);
  });

  it("gives all captions a colour and an outline, and one of them its own", async () => {
    const { user, captions, store } = await setup();
    const type = async (label: string, text: string) => {
      const field = screen.getByRole("textbox", { name: label });
      await user.clear(field);
      await user.type(field, `${text}{Enter}`);
    };
    expect(screen.getByRole("textbox", { name: "Colour" })).toHaveValue("FFFFFF");
    expect(screen.getByRole("textbox", { name: "Outline in pixels" })).toHaveValue("0");
    await type("Colour", "ffd400");
    await waitFor(() => expect(captions().style.color).toBe("#ffd400"));
    // Choosing its colour first is asking for an outline, also the one that shows already.
    const swatch = screen.getByLabelText("Pick the outline colour");
    expect(swatch).toHaveValue("#000001");
    await type("Outline colour", "000000");
    await waitFor(() => expect(captions().style).toMatchObject({ outlineColor: "#000000", outline: 4 }));
    expect(swatch).toHaveValue("#000000");
    await act(async () => void (await store.getState().undo()));
    await type("Outline colour", "c00");
    await waitFor(() => expect(captions().style).toMatchObject({ outlineColor: "#cc0000", outline: 4 }));
    await type("Outline in pixels", "6");
    await waitFor(() => expect(captions().style.outline).toBe(6));
    await user.click(screen.getByRole("radio", { name: "Only this one" }));
    expect(screen.getByRole("textbox", { name: "Colour" })).toHaveValue("FFD400");
    await type("Outline in pixels", "0");
    await waitFor(() => expect(captions().cues[1]!.style).toEqual({ outline: 0 }));
    expect(captions().style.outline).toBe(6);
    await type("Outline in pixels", "201");
    expect(screen.getByText("Outline goes from 0 to 200.")).toBeInTheDocument();
    await act(async () => void (await store.getState().undo()));
    expect(captions().cues[1]!.style).toBeUndefined();
  });

  it("saves a size typed for all captions for all, also when one of them is chosen before it is saved", async () => {
    const { user, captions } = await setup();
    await user.clear(size());
    await user.type(size(), "90");
    await user.click(screen.getByRole("radio", { name: "Only this one" }));
    await waitFor(() => expect(captions().style.size).toBe(90));
    expect(captions().cues[1]!.style).toBeUndefined();
  });

  it("offers only DM Sans where the engine can't draw another font, and says why (0.35)", async () => {
    class EngineFonts extends FixtureClient {
      override unsupported(cap: Capability) {
        return cap === "captionFont" ? CAPTION_FONT : super.unsupported(cap);
      }
    }
    const { user } = await setup(false, new EngineFonts());
    await user.click(screen.getByRole("button", { name: /^Font/ }));
    expect(screen.getAllByRole("option").map((o) => o.textContent)).toEqual(["DM Sans"]);
    expect(screen.getByRole("button", { name: /^Font/ }).closest("[title]")).toHaveAttribute("title", CAPTION_FONT);
  });

  it("can't change a locked track's style, and says why", async () => {
    const { user, captions } = await setup(true);
    expect(size()).toBeDisabled();
    expect(screen.getByText("The captions track is locked.")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Unlock" }));
    expect(captions().locked).toBe(false);
    expect(size()).toBeEnabled();
  });
});
