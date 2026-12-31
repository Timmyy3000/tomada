import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { EnginePicture } from "../../../adapter/engine/engineClient";
import { EngineError } from "../../../adapter/engine/mcp";
import { toSequence } from "../../../adapter/engine/mapping";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { forgetUnplayable, reportUnplayable } from "../../../adapter/playability";
import { maxRadius } from "../../../domain/effects";
import { createEditorStore, StoreContext } from "../../../state/store";
import { UnplayableMark } from "../../media/UnplayableMark";
import { EffectsSection } from "../../properties/EffectsSection";
import { Viewer } from "../Viewer";

const FPS = { n: 30n, d: 1n };
const dusk = { id: "d", effect: "film_look", hash: "f".repeat(64), params: { amount: 0.6, tint: "#ffb46a" } };
const engineClip = {
  id: "c-street", media: "m", stream: "video" as const, track: 0, start: "0", source_in: "0", duration: "6",
  effects: [{ id: "b", effect: "blur", radius: 12 }, dusk],
  keyframes: [{ property: "effect" as const, effect: "d", param: "tint", keys: [{ at: "0", value: "#ffffff" as unknown as number, ease: "linear" as const }] }],
};

/** The demo project, with an engine that draws once its effects are allowed. */
async function setup(allowed = false) {
  const client = new FixtureClient() as FixtureClient & { enginePicture: () => EnginePicture; allowEffects: (id: string) => Promise<void> };
  const state = { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", clips: [engineClip] } };
  const draw = async (url: string) => {
    if (!allowed) throw new EngineError("effect_not_allowed", 'clip "c-street" uses the effect "film_look", which came with this project');
    return url;
  };
  const engine: EnginePicture = { state, fps: FPS, frame: () => draw("asset://still"), stretch: () => draw("asset://part"), drawn: async () => new Map(), room: async () => ({ removed: [], fits: true }), prune: async () => {} };
  client.enginePicture = () => engine;
  client.allowEffects = vi.fn(async () => void (allowed = true));
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  return { client, store };
}

beforeEach(() => forgetUnplayable());

describe("effect files (docs/effect-files.md)", () => {
  it("come from the engine by name; their values and keys stay the agent's", () => {
    const clip = toSequence({ frame_rate: "30", audio_rate: 48000, clips: [engineClip] }, { width: 1920, height: 1080 }, FPS).clips[0]!;
    expect(clip.effects).toEqual([{ id: "b", effect: "blur", radius: 12 }, { id: "d", effect: "film_look", radius: 0 }]);
    expect(clip.keyframes).toBeUndefined();
    // A file's own param can be called "radius" too: it isn't Blur's.
    const radius = (effect: string) => ({ property: "effect" as const, effect, param: "radius", keys: [{ at: "0", value: 3, ease: "linear" as const }] });
    // Nor has the app controls for a mask's.
    const mask = { property: "mask" as const, param: "feather", keys: [{ at: "0", value: 3, ease: "linear" as const }] };
    const both = { ...engineClip, keyframes: [radius("d"), radius("b"), mask] };
    expect(toSequence({ frame_rate: "30", audio_rate: 48000, clips: [both] }, { width: 1920, height: 1080 }, FPS).clips[0]!.keyframes).toMatchObject([{ effect: "b", param: "radius" }]);
    expect(maxRadius(clip.effects!, "b")).toBe(100);
  });

  it("show in Properties under their own name, with a switch and a bin and no radius", async () => {
    const { store } = await setup(true);
    const edit = vi.fn(async () => true);
    store.setState({ edit });
    const clip = { ...store.getState().project!.sequence.clips[0]!, effects: [{ id: "d", effect: "film_look", radius: 0 }] };
    render(<StoreContext.Provider value={store}><EffectsSection clip={clip} name="Street" locked={false} picture /></StoreContext.Provider>);
    expect(screen.getByText("Film look")).toBeInTheDocument();
    expect(screen.queryByText("Blur")).toBeNull();
    expect(screen.queryByRole("slider")).toBeNull();
    await userEvent.setup({ delay: null }).click(screen.getByRole("switch", { name: "Film look on Street" }));
    expect(edit).toHaveBeenCalledWith({ type: "updateEffect", clipId: clip.id, id: "d", patch: { bypass: true } }, "Turned Film look off for Street", "Turn Film look off for Street");
  });

  it("from someone else's computer wait for Allow, then draw", async () => {
    const { client, store } = await setup();
    render(<StoreContext.Provider value={store}><Viewer /></StoreContext.Provider>);
    expect(await screen.findByText("This project uses effects made on another computer")).toBeInTheDocument();
    expect(client.allowEffects).not.toHaveBeenCalled();
    await userEvent.setup({ delay: null }).click(screen.getByRole("button", { name: "Allow effects" }));
    await vi.waitFor(() => expect(screen.queryByRole("button", { name: "Allow effects" })).toBeNull());
    expect(client.allowEffects).toHaveBeenCalledWith("p-walkthrough");
    await vi.waitFor(() => expect(document.querySelector('img[src^="asset://still"]')).not.toBeNull());
  });

  it("are asked about as soon as a project with them was brought in, and no more once one goes on", async () => {
    const { store } = await setup(true);
    render(<StoreContext.Provider value={store}><Viewer /></StoreContext.Provider>);
    const { project, frame } = store.getState();
    act(() => store.setState({ effectsAsk: { projectId: project!.id, frame } }));
    expect(screen.getByRole("button", { name: "Allow effects" })).toBeInTheDocument();
    act(() => store.getState().seek(frame + 1));
    expect(screen.queryByRole("button", { name: "Allow effects" })).toBeNull();
    act(() => store.getState().seek(frame));
    await userEvent.setup({ delay: null }).click(screen.getByRole("button", { name: "Allow effects" }));
    await vi.waitFor(() => expect(screen.queryByRole("button", { name: "Allow effects" })).toBeNull());
  });

  it("say so on the spot when the permission couldn't be saved", async () => {
    const { client, store } = await setup();
    client.allowEffects = async () => Promise.reject(EngineError.own("io", "Tomada couldn’t save that these effects are allowed."));
    render(<StoreContext.Provider value={store}><Viewer /></StoreContext.Provider>);
    await userEvent.setup({ delay: null }).click(await screen.findByRole("button", { name: "Allow effects" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("couldn’t save that these effects are allowed");
    expect(screen.getByRole("button", { name: "Allow effects" })).toBeEnabled();
  });
});

it("marks a file the web view can't decode only where nothing else draws it", async () => {
  const asset = { id: "x", name: "bake.mkv", kind: "video", duration: 30, hasAudio: false, status: "ready", addedAt: 0 } as const;
  act(() => reportUnplayable(asset, { part: "picture", reason: "No.", fix: "" }));
  const mark = (client: FixtureClient) => render(<StoreContext.Provider value={createEditorStore(client)}><UnplayableMark asset={asset} /></StoreContext.Provider>).container;
  expect(mark(new FixtureClient())).not.toBeEmptyDOMElement();
  expect(mark((await setup()).client)).toBeEmptyDOMElement();
});
