import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { BroughtStep } from "../../../adapter/client";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Id, Project, Sequence } from "../../../domain/types";
import { sceneId, sceneOf } from "../../../domain/versions";
import { createEditorStore, selectActiveChat, StoreContext } from "../../../state/store";
import { putSceneFilm, sceneIdOf } from "../../../test/sceneFilm";
import { useAgentWork } from "../../timeline/agentWork";
import { Timeline } from "../../timeline/Timeline";

const line = () => document.querySelector("[data-agent-line]");
const lit = (id: string) => document.querySelector(`[data-clip-id="${id}"] [data-agent-lit]`);

async function setup() {
  const client = new FixtureClient();
  const id = putSceneFilm(client);
  let brought: BroughtStep[] = [];
  let revision = 0;
  Object.assign(client, { changedElsewhere: async () => true, broughtBy: () => brought });
  const store = createEditorStore(client);
  await store.getState().openProject(id);
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
  /** An agent's edit in a scene, or with null in the film. */
  const agent = (scene: Id | null, change: (seq: Sequence) => void) =>
    act(async () => {
      const p = (client as unknown as { projects: Map<Id, Project> }).projects.get(sceneId(id, scene))!;
      p.sequence = structuredClone(p.sequence);
      change(p.sequence);
      brought = [{ revision: ++revision, author: "claude-code", ...(scene ? { scene } : {}) }];
      await store.getState().syncExternal();
    });
  const here = () => sceneOf(store.getState().project!.id);
  const go = (scene: Id | null) => act(async () => void (await store.getState().openScene(scene)));
  return { store, agent, here, go };
}
const word = (seq: Sequence) => void (seq.layers = seq.layers!.map((l) => (l.id === "w1" ? { ...l, words: "Prices" } : l)));
const later = (id: Id) => (seq: Sequence) => void (seq.clips = seq.clips.map((c) => (c.id === id ? { ...c, start: c.start + 30 } : c)));

describe("an agent at work in a scene", () => {
  afterEach(() => useAgentWork.setState({ following: false }));

  it("lights up the scene's block in the film, says which it is, and Follow goes in", async () => {
    const { agent, here } = await setup();
    await agent(sceneIdOf(4), word);
    expect(line()).toHaveTextContent("Claude in scene 4");
    expect(lit("c-4")).toBeInTheDocument();
    expect(document.querySelectorAll("[data-agent-lit]")).toHaveLength(1);
    // Nobody is moved who didn't ask for it.
    expect(here()).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Follow" }));
    await waitFor(() => expect(here()).toBe(sceneIdOf(4)));
    expect(useAgentWork.getState().following).toBe(true);
  });

  it("says so beside another scene, moves nobody, and marks it in the list", async () => {
    const { store, agent, here, go } = await setup();
    await go(sceneIdOf(11));
    const before = store.getState().project!.sequence;
    await agent(sceneIdOf(4), word);
    expect([here(), store.getState().project!.sequence]).toEqual([sceneIdOf(11), before]);
    expect(line()).toHaveTextContent("Claude in scene 4");
    expect(document.querySelector("[data-agent-lit]")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Scene 11, The lighthouse keeper" }));
    expect(screen.getByRole("menuitemradio", { name: /^Scene 4,/ })).toHaveTextContent("Claude");
    expect(screen.getByRole("menuitemradio", { name: /^Scene 5,/ })).not.toHaveTextContent("Claude");
    await agent(null, later("v-11"));
    expect(line()).toHaveTextContent("Claude in the film");
  });

  it("shows what it does as ever in the scene that is open, and afterwards says where that was", async () => {
    const { agent, go } = await setup();
    await go(sceneIdOf(4));
    await agent(sceneIdOf(4), word);
    expect(line()).toHaveTextContent(/^Claude changed “.*Prices/);
    await go(null);
    expect(line()).toHaveTextContent(/^Claude in scene 4: changed “.*Prices/);
    await go(sceneIdOf(5));
    expect(line()).toHaveTextContent(/^Claude in scene 4: changed/);
  });

  it("is followed from scene to scene", async () => {
    const { agent, here } = await setup();
    await agent(sceneIdOf(4), word);
    fireEvent.click(screen.getByRole("button", { name: "Follow" }));
    await waitFor(() => expect(here()).toBe(sceneIdOf(4)));
    await agent(sceneIdOf(7), word);
    await waitFor(() => expect(here()).toBe(sceneIdOf(7)));
    await agent(null, later("v-11"));
    await waitFor(() => expect(here()).toBeNull());
  });
});

it("a message carries the scene that is open, and what was pointed at the scene it is in or shows, by id and name", async () => {
  const { store, go } = await setup();
  const add = (clipId: Id) => store.getState().addReference({ id: `r-${clipId}`, target: { kind: "clip", clipId, label: clipId, trackRef: "V1", start: 0, end: 30 } });
  act(() => add("c-11"));
  await go(sceneIdOf(4));
  act(() => (add("p1"), add("p1")));
  await go(sceneIdOf(5));
  // The same id in another scene is another clip.
  act(() => add("p1"));
  const [four, five, eleven] = [["scene-4", "The market opens"], ["scene-5", "Names on the boards"], ["scene-11", "The lighthouse keeper"]].map(([id, name]) => ({ id, name }));
  expect(selectActiveChat(store.getState())!.draftReferences.map((r) => [r.scene, r.shows])).toEqual([[undefined, eleven], [four, undefined], [five, undefined]]);
});
