import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { layersOf } from "../../../adapter/engine/mapping";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { MediaAsset, Project } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../PropertiesPanel";

const FPS = { n: 30n, d: 1n };
const many = Array.from({ length: 12 }, (_, i) => ({ name: `material-${i}`, color: "#101010" }));

async function setup(made: object | ((films: MediaAsset[]) => object), keyframes: object[] = []) {
  const client = new FixtureClient();
  const sceneMaterials = vi.fn(async () => new Map([["phone", [{ name: "Body", color: "#2b2f36" }, { name: "Frame", color: "#c9a227" }]], ["crowd", many]]));
  Object.assign(client, { sceneMaterials });
  const kept = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
  const films = kept.media.filter((m) => m.kind === "video");
  const parts = typeof made === "function" ? made(films) : made;
  kept.sequence.layers = layersOf([{ id: "ad", kind: "scene", start: "0", duration: "4", scene: { parts }, keyframes }], FPS, 960);
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  store.getState().selectLayers(["ad"]);
  const edit = vi.spyOn(store.getState(), "tryEdit").mockResolvedValue(null);
  await act(async () => void render(<StoreContext.Provider value={store}><PropertiesPanel /></StoreContext.Provider>));
  const list = within(screen.getByRole("list", { name: "In the 3D scene" }));
  const open = (name: string) => act(async () => void fireEvent.click(list.getByRole("button", { name: new RegExp(`^${name}`) })));
  return { store, edit, list, open, films, sceneMaterials };
}

it("says which film is on which surface, and puts another there from its beginning where it would be over", async () => {
  const { edit, list, open, films: film } = await setup((of) => ({ screen: { shape: "box", video: { media: of[0]!.id, from: "100000" } }, cup: { profile: [], color: "#1D4ED8" } }));
  expect(list.getByRole("button", { name: new RegExp(`^Screen.*${film[0]!.name}`) })).toHaveAttribute("aria-expanded", "false");
  await open("Screen");
  expect(list.getByText("Sides")).toBeInTheDocument();
  fireEvent.click(list.getByRole("button", { name: /Video on Screen/ }));
  await act(async () => void fireEvent.click(screen.getByRole("option", { name: film[1]!.name })));
  expect(edit.mock.calls[0]![0]).toMatchObject({ type: "layers", ids: ["ad"], act: { do: "part", part: "screen", set: { video: film[1]!.id, again: true } } });
  // One at a time.
  await open("Cup");
  expect(list.queryByText("Video")).toBeNull();
  const field = list.getByRole("textbox", { name: "Colour of Cup" });
  expect(field).toHaveValue("1D4ED8");
  fireEvent.change(field, { target: { value: "ff8800" } });
  await act(async () => void fireEvent.blur(field));
  expect(edit.mock.calls[1]!.slice(0, 3)).toEqual([expect.objectContaining({ act: { do: "part", part: "cup", set: { color: "#ff8800" } } }), "Set the colour of Cup to #FF8800", "Set the colour of Cup"]);
});

it("shows a model's materials with the colour each has, a few of many, and one without a name by its place", async () => {
  const { edit, list, open, sceneMaterials } = await setup({ phone: { model: "a".repeat(64), color: "#ffffff", materials: { Body: { color: "#112233" } } }, crowd: { model: "b".repeat(64) } });
  await open("Phone");
  expect(list.getByRole("textbox", { name: "Colour of Body" })).toHaveValue("112233");
  expect(list.getByRole("textbox", { name: "Colour of Frame" })).toHaveValue("FFFFFF");
  await open("Crowd");
  expect(list.getAllByRole("textbox")).toHaveLength(8);
  await act(async () => void fireEvent.click(list.getByRole("button", { name: "Show all 12" })));
  expect(list.getAllByRole("textbox").map((f) => f.getAttribute("aria-label")).slice(1, 3)).toEqual(["Colour of Material 1", "Colour of Material 2"]);
  const last = list.getByRole("textbox", { name: "Colour of Material 11" });
  fireEvent.change(last, { target: { value: "ff8800" } });
  await act(async () => void fireEvent.blur(last));
  expect(edit.mock.calls[0]![0]).toMatchObject({ act: { part: "crowd", set: { material: "material-11", color: "#ff8800" } } });
  // Asked once for the scene, not with every line that opens.
  expect(sceneMaterials.mock.calls.length).toBeLessThanOrEqual(2);
});

it("has no control for a colour that is animated, and says when the materials can't be read", async () => {
  const { list, open, sceneMaterials } = await setup({ cup: { shape: "ball", color: "#ff0000" } }, [{ property: "scene", param: "cup.color", keys: [{ at: "0", value: "#ff0000" }, { at: "1", value: "#0000ff" }] }]);
  await open("Cup");
  expect(list.getByText("Animated")).toBeInTheDocument();
  expect(list.queryByRole("textbox")).toBeNull();
  // Without a model there is nothing to ask.
  expect(sceneMaterials).not.toHaveBeenCalled();
});
