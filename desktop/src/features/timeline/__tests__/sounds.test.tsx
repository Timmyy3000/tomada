import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Clip, Project } from "../../../domain/types";
import { createEditorStore, StoreContext } from "../../../state/store";
import { PropertiesPanel } from "../../properties/PropertiesPanel";
import { Timeline } from "../Timeline";

it("shows a made sound under its name, and in Properties what it is set to and no control for pictures", async () => {
  const client = new FixtureClient();
  const kept = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
  const track = kept.sequence.tracks.find((t) => t.ref === "A1")!;
  const made: Clip = {
    id: "hit", trackId: track.id, assetId: "c".repeat(64), start: 900, sourceIn: 0, duration: 53,
    made: { asset: { id: "c".repeat(64), name: "Impact", kind: "audio", duration: Number.MAX_SAFE_INTEGER, hasAudio: true, status: "ready", addedAt: 0 }, fps: 30, params: [{ name: "Weight", value: "0.8" }] },
    effects: [{ id: "p", effect: "phone", radius: 0 }],
  };
  kept.sequence.clips = [...kept.sequence.clips.filter((c) => c.trackId !== track.id), made];
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
      <PropertiesPanel />
    </StoreContext.Provider>,
  );
  expect(screen.getByRole("button", { name: /^Impact, A1/ })).toBeInTheDocument();
  expect(screen.queryByText("Missing media")).toBeNull();
  act(() => store.getState().selectClips(["hit"]));
  fireEvent.click(screen.getByRole("button", { name: /^Sound/ }));
  expect(screen.getByText("Weight").parentElement).toHaveTextContent("Weight0.8");
  fireEvent.click(screen.getByRole("button", { name: /^Effects/ }));
  expect(screen.getByRole("switch", { name: "Phone on Impact" })).toBeChecked();
  expect(screen.queryByRole("button", { name: "Add effect" })).toBeNull();
  expect(screen.queryByText("Transform")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /^Time/ }));
  expect(screen.queryByText("From")).toBeNull();
});

it("goes along in the hand with the moment it hangs on, and only that one", async () => {
  const client = new FixtureClient();
  const kept = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
  const track = kept.sequence.tracks.find((t) => t.ref === "A1")!;
  const made = (id: string, start: number, startsOn?: string): Clip => ({
    id, trackId: track.id, assetId: "c".repeat(64), start, sourceIn: 0, duration: 30,
    made: { asset: { id: "c".repeat(64), name: id, kind: "audio", duration: 30, hasAudio: true, status: "ready", addedAt: 0 }, fps: 30, params: [], ...(startsOn ? { startsOn } : {}) },
  });
  kept.sequence.clips = [...kept.sequence.clips.filter((c) => c.trackId !== track.id), made("Hangs", 30, "boom"), made("Stays", 600)];
  kept.sequence.moments = [{ id: "boom", at: 30 }];
  const store = createEditorStore(client);
  await store.getState().openProject("p-walkthrough");
  store.setState({ snapping: false, zoom: 8 });
  render(<StoreContext.Provider value={store}><Timeline /></StoreContext.Provider>);
  const left = (name: string) => parseFloat(screen.getByRole("button", { name: new RegExp(`^${name}, A1`) }).style.left);
  const was = [left("Hangs"), left("Stays")] as const;
  fireEvent.pointerDown(document.querySelector('[data-moment="boom"]')!, { button: 0, clientX: 300 });
  fireEvent.pointerMove(window, { clientX: 500 });
  expect(left("Hangs") - was[0]).toBeGreaterThan(100);
  expect(left("Stays")).toBe(was[1]);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(left("Hangs")).toBe(was[0]);
});
