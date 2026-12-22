import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../../properties/PropertiesPanel";
import { EffectsPanel } from "../EffectsPanel";
import { useLayout } from "../../../app/layout/store";

vi.setConfig({ testTimeout: 20_000 });

async function setup(client = new FixtureClient()) {
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  act(() => store.getState().setRailTool("effects"));
  render(
    <StoreContext.Provider value={store}>
      <EffectsPanel />
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  return { store, user: userEvent.setup({ delay: null }) };
}
type Store = Awaited<ReturnType<typeof setup>>["store"];
const product = (store: Store) => store.getState().project!.sequence.clips.find((c) => c.id === "c-product")!;
const tile = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name}`) });

describe("Effects: preview and apply a filter (17A/B)", () => {
  it("asks for a clip first, and its tiles do nothing until then", async () => {
    const { store, user } = await setup();
    expect(screen.getByText("Select a video clip to add one. These show the clip under the playhead.")).toBeInTheDocument();
    await user.click(tile("Blur"));
    expect(store.getState().effectPreview).toBeNull();
  });

  it("drops the Blur preview when the left column collapses, as Apply and Cancel go off screen (review)", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await user.click(tile("Blur"));
    expect(store.getState().effectPreview).not.toBeNull();
    try {
      act(() => useLayout.getState().setCollapsed("left", true));
      expect(store.getState().effectPreview).toBeNull();
      expect(product(store).effects).toBeUndefined();
    } finally {
      act(() => useLayout.getState().reset());
    }
  });

  it("previews Blur 12 px in the viewer only, and Cancel saves nothing", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await user.click(tile("Blur"));
    expect(store.getState().effectPreview).toEqual({ clipId: "c-product", effects: [{ id: "fx1", effect: "blur", radius: 12 }], label: "Blur" });
    expect(tile("Blur")).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText("Blur · 12 px")).toBeInTheDocument();
    expect(product(store).effects).toBeUndefined();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(store.getState().effectPreview).toBeNull();
    expect(product(store).effects).toBeUndefined();
    expect(store.getState().canUndo).toBe(false);
  });

  it("applies to the named clip as one undoable edit, and Properties shows its Blur", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await user.click(tile("Blur"));
    await user.click(screen.getByRole("button", { name: "Apply to product.mp4" }));
    await waitFor(() => expect(product(store).effects).toEqual([{ id: "fx1", effect: "blur", radius: 12 }]));
    expect(store.getState().effectPreview).toBeNull();
    expect(store.getState().toast?.text).toBe("Applied Blur to product.mp4");
    expect(screen.getByRole("textbox", { name: "Blur radius in pixels" })).toHaveValue("12");
    await act(() => store.getState().undo());
    expect(product(store).effects).toBeUndefined();
    expect(store.getState().canUndo).toBe(false);
  });

  it("drops the preview when another clip is selected, or on Escape", async () => {
    const { store, user } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await user.click(tile("Blur"));
    act(() => store.getState().selectClips(["c-beach"]));
    expect(store.getState().effectPreview).toBeNull();
    await user.click(tile("Blur"));
    fireEvent.keyDown(tile("Blur"), { key: "Escape" });
    expect(store.getState().effectPreview).toBeNull();
  });

  it("offers only what works, and names what is on the clip, the film's own effect files too", async () => {
    const { store } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    const tiles = () => screen.getAllByRole("button", { pressed: false }).map((b) => b.textContent);
    expect(tiles()).toEqual(["Blur"]);
    expect(screen.queryByText(/coming soon/i)).toBeNull();
    const p = store.getState().project!;
    act(() => store.setState({ project: { ...p, sequence: { ...p.sequence, clips: p.sequence.clips.map((c) => (c.id === "c-product" ? { ...c, effects: [{ id: "fx1", effect: "founder_grade", radius: 0 }, { id: "fx2", effect: "blur", radius: 4, bypass: true as const }] } : c)) } } }));
    expect(screen.getByText("Founder grade is on")).toBeInTheDocument();
    act(() => store.getState().setRailTool("motion"));
    expect(tiles()).toEqual(["Zoom in"]);
  });

  it("filters tiles by name", async () => {
    const { user } = await setup();
    await user.click(screen.getByRole("button", { name: "Search effects" }));
    await user.type(screen.getByRole("searchbox", { name: "Search effects" }), "bl");
    expect(tile("Blur")).toBeInTheDocument();
    await user.type(screen.getByRole("searchbox", { name: "Search effects" }), "zz");
    expect(screen.getByText("No effects match “blzz”.")).toBeInTheDocument();
  });

  it("Settings opens Effects in Properties, which is in front already but folded", async () => {
    const { store, user } = await setup();
    await act(() => store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id: "fx1", effect: "blur", radius: 12 } }, "x"));
    act(() => store.getState().selectClips(["c-product"]));
    expect(screen.queryByRole("slider", { name: "Blur radius" })).toBeNull();
    for (let i = 0; i < 2; i++) {
      await user.click(screen.getByRole("button", { name: "Settings" }));
      expect(screen.getByRole("slider", { name: "Blur radius" })).toBeInTheDocument();
      await user.click(screen.getByRole("button", { name: /^Effects/, expanded: true }));
      expect(screen.queryByRole("slider", { name: "Blur radius" })).toBeNull();
    }
  });

  it("keeps Apply unavailable, with the reason, where effects can't be saved", async () => {
    const client = new FixtureClient();
    const real = client.unsupported.bind(client);
    vi.spyOn(client, "unsupported").mockImplementation((cap) => (cap === "addEffect" ? "The engine has no clip effects yet." : real(cap)));
    const { store, user } = await setup(client);
    act(() => store.getState().selectClips(["c-product"]));
    await user.click(tile("Blur"));
    expect(screen.getByRole("button", { name: "Apply to product.mp4" })).toBeDisabled();
    expect(screen.getAllByText("The engine has no clip effects yet.").length).toBeGreaterThan(0);
  });
});

describe("Properties: a clip's Blur (17B)", () => {
  async function blurred() {
    const s = await setup();
    act(() => s.store.getState().selectClips(["c-product"]));
    await act(() => s.store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id: "fx1", effect: "blur", radius: 12 } }, "Applied Blur to product.mp4"));
    await s.user.click(screen.getByRole("button", { name: /^Effects/ }));
    return s;
  }
  const radius = (store: Store) => product(store).effects?.[0]?.radius;

  it("shows a drag in the viewer as it moves and saves it once, as one undo step", async () => {
    const { store } = await blurred();
    const slider = screen.getByRole("slider", { name: "Blur radius" });
    fireEvent.change(slider, { target: { value: "18" } });
    fireEvent.change(slider, { target: { value: "24" } });
    expect(store.getState().effectPreview).toEqual({ clipId: "c-product", dragged: "fx1", effects: [{ id: "fx1", effect: "blur", radius: 24 }] });
    expect(radius(store)).toBe(12);
    fireEvent.pointerUp(slider);
    await waitFor(() => expect(radius(store)).toBe(24));
    expect(store.getState().effectPreview).toBeNull();
    await act(() => store.getState().undo());
    expect(radius(store)).toBe(12);
  });

  it("types a radius, kept whole, and refuses one out of range with the reason", async () => {
    const { store, user } = await blurred();
    const field = screen.getByRole("textbox", { name: "Blur radius in pixels" });
    await user.clear(field);
    await user.type(field, "30{Enter}");
    await waitFor(() => expect(radius(store)).toBe(30));
    await user.clear(field);
    await user.type(field, "500{Enter}");
    expect(await screen.findByRole("alert")).toHaveTextContent("Blur radius goes from 0 to 100.");
    expect(field).toHaveValue("500");
    expect(radius(store)).toBe(30);
  });

  it("leaves the radius as it was when its box is cleared, with no edit", async () => {
    const { store, user } = await blurred();
    const edit = vi.spyOn(store.getState(), "edit");
    const field = screen.getByRole("textbox", { name: "Blur radius in pixels" });
    await user.clear(field);
    await user.type(field, "   ");
    act(() => field.blur());
    expect(field).toHaveValue("12");
    expect(radius(store)).toBe(12);
    expect(edit).not.toHaveBeenCalled();
  });

  it("never brings back an effect removed while another was being previewed", async () => {
    const { store, user } = await blurred();
    await act(() => store.getState().edit({ type: "updateEffect", clipId: "c-product", id: "fx1", patch: { radius: 40 } }, "x"));
    await user.click(tile("Blur"));
    expect(store.getState().effectPreview?.effects).toHaveLength(2);
    // The preview was built on fx1: removing it (or Undo, or the agent's edit) drops the preview.
    await act(() => store.getState().edit({ type: "removeEffect", clipId: "c-product", id: "fx1" }, "Removed Blur"));
    expect(store.getState().effectPreview).toBeNull();
    await user.click(tile("Blur"));
    await user.click(screen.getByRole("button", { name: "Apply to product.mp4" }));
    await waitFor(() => expect(product(store).effects).toEqual([{ id: "fx1", effect: "blur", radius: 12 }]));
    await user.click(tile("Blur"));
    await act(() => store.getState().undo());
    expect(store.getState().effectPreview).toBeNull();
  });

  it("drops a preview when another project opens", async () => {
    const { store, user } = await blurred();
    await user.click(tile("Blur"));
    await act(() => store.getState().openProject("p-walkthrough"));
    expect(store.getState().effectPreview).toBeNull();
  });

  it("keeps a clip's blurs under the 192 cap: Apply is off, a radius past it is refused, the demo refuses", async () => {
    const { store, user } = await blurred();
    for (const [id, radius] of [["fx1", 100], ["fx2", 100], ["fx3", 100], ["fx4", 82]] as const) {
      if (id === "fx1") await act(() => store.getState().edit({ type: "updateEffect", clipId: "c-product", id, patch: { radius } }, "x"));
      else await act(() => store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id, effect: "blur", radius } }, "x"));
    }
    expect(product(store).effects).toHaveLength(4);
    await user.click(tile("Blur"));
    expect(screen.getByRole("button", { name: "Apply to product.mp4" })).toBeDisabled();
    expect(screen.getByText("This clip’s blur is already at its limit.")).toBeInTheDocument();
    const fields = screen.getAllByRole("textbox", { name: "Blur radius in pixels" });
    await user.clear(fields[3]!);
    await user.type(fields[3]!, "50{Enter}");
    await waitFor(() => expect(product(store).effects?.[3]?.radius).toBe(50));
    await user.clear(fields[3]!);
    await user.type(fields[3]!, "95{Enter}");
    expect(await screen.findByRole("alert")).toHaveTextContent("Blur radius goes from 0 to 82.");
    expect(product(store).effects?.[3]?.radius).toBe(50);
    await user.clear(fields[3]!);
    await user.type(fields[3]!, "82{Enter}");
    await waitFor(() => expect(product(store).effects?.[3]?.radius).toBe(82));
    await act(() => store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id: "fx5", effect: "blur", radius: 12 } }, "x"));
    expect(product(store).effects).toHaveLength(4);
  });

  it("bypasses with the eye, resets and removes, each one edit", async () => {
    const { store, user } = await blurred();
    await user.click(screen.getByRole("switch", { name: "Blur on product.mp4" }));
    await waitFor(() => expect(product(store).effects?.[0]?.bypass).toBe(true));
    await user.click(screen.getByRole("switch", { name: "Blur on product.mp4" }));
    await waitFor(() => expect(product(store).effects?.[0]).not.toHaveProperty("bypass"));
    await act(() => store.getState().edit({ type: "updateEffect", clipId: "c-product", id: "fx1", patch: { radius: 40 } }, "x"));
    await user.click(screen.getByRole("button", { name: "More for Blur on product.mp4" }));
    await user.click(screen.getByRole("menuitem", { name: "Reset to 12 px" }));
    await waitFor(() => expect(radius(store)).toBe(12));
    await user.click(screen.getByRole("button", { name: "More for Blur on product.mp4" }));
    await user.click(screen.getByRole("menuitem", { name: "Remove effect" }));
    await waitFor(() => expect(product(store).effects).toBeUndefined());
    await user.click(screen.getByRole("button", { name: "Effects" }));
    expect(screen.getByRole("button", { name: "Effects None" })).toBeInTheDocument();
  });

  it("opens Effects from +, and has no Effects section for sound clips", async () => {
    const { store, user } = await blurred();
    act(() => store.getState().setRailTool("media"));
    act(() => useLayout.getState().setCollapsed("left", true));
    await user.click(screen.getByRole("button", { name: "Add effect" }));
    expect(store.getState().railTool).toBe("effects");
    expect(useLayout.getState().layout.left.collapsed).toBe(false);
    act(() => store.getState().selectClips(["c-music"]));
    expect(screen.queryByRole("button", { name: /^Effects/, expanded: false })).toBeNull();
  });

  it("treats the sound half of a video as sound: no Effects in Properties, no target here (review P1)", async () => {
    const { store } = await setup();
    // Alt-click picks the sound clip alone; it shares its asset (a video) with the picture clip.
    const sound = store.getState().project!.sequence.clips.find((c) => c.trackId === "t-a1" && c.assetId === "m-interview")!;
    act(() => store.getState().selectClips([sound.id]));
    expect(screen.queryByRole("heading", { name: /^Effects(?! work)/ })).toBeNull();
    expect(screen.getByRole("heading", { name: "Effects work on video clips" })).toBeInTheDocument();
    expect(screen.getByText("interview-b.mp4 is sound here. Its settings are in Properties.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Blur/ })).toBeNull();
    act(() => store.getState().setRailTool("motion"));
    expect(screen.getByRole("heading", { name: "Motion works on video clips" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Zoom in" })).toBeNull();
  });

  it("drops a preview when an added clip takes over as the target, so none shows without Apply or Cancel (review P2)", async () => {
    const { store, user } = await setup();
    // Blur picked on the interview (V1); adding product.mp4 on V2 above makes that the target.
    act(() => store.getState().selectClips(["c-interview"]));
    await user.click(tile("Blur"));
    expect(store.getState().effectPreview?.clipId).toBe("c-interview");
    act(() => store.getState().selectClips(["c-product"], true));
    expect(store.getState().effectPreview).toBeNull();
    expect(store.getState().project!.sequence.clips.find((c) => c.id === "c-interview")!.effects ?? []).toEqual([]);
  });
});
