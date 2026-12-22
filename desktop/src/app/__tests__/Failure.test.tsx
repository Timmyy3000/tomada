import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FixtureClient } from "../../adapter/fixtureClient";
import { MediaPanel } from "../../features/media/MediaPanel";
import { createEditorStore, StoreContext, type EditorState } from "../../state/store";
import { App } from "../App";
import { AppBoundary, PanelBoundary } from "../Failure";

beforeEach(() => void vi.spyOn(console, "error").mockImplementation(() => {}));
afterEach(() => vi.restoreAllMocks());

const user = () => userEvent.setup({ delay: null });
const show = (client: FixtureClient, initial: Partial<EditorState>) => render(<App client={client} initial={{ screen: "editor", ...initial }} />);

it("keeps a failure in one panel inside that panel, and draws it again on request", async () => {
  const client = new FixtureClient();
  const project = await client.openProject("p-walkthrough");
  // A file whose length only Media shows, and can't.
  const bad = { ...project.media[0]!, id: "bad", duration: 1n as unknown as number };
  show(client, { project: { ...project, media: [...project.media, bad] } });
  const failed = document.querySelector<HTMLElement>("[data-panel-failed]")!;
  expect(document.querySelectorAll("[data-panel-failed]")).toHaveLength(1);
  expect(failed).toHaveTextContent("Media stopped working");
  // The others go on.
  expect(document.querySelector("[data-clip-id]")).not.toBeNull();
  expect(screen.getByRole("menubar", { name: "Editor" })).toBeInTheDocument();

  bad.duration = 30;
  await user().click(within(failed).getByRole("button", { name: "Show it again" }));
  expect(document.querySelector("[data-panel-failed]")).toBeNull();
  expect(screen.getByRole("listbox", { name: "All media" })).toBeInTheDocument();
});

it("shows what happened instead of a blank window, and brings the project back", async () => {
  const client = new FixtureClient();
  const project = await client.openProject("p-walkthrough");
  const opened = vi.spyOn(client, "openProject");
  // Something the editor's own frame can't draw.
  show(client, { project: { ...project, name: {} as string }, playing: true });
  const alert = await screen.findByRole("alert");
  expect(within(alert).getByRole("heading")).toHaveTextContent("Tomada ran into a problem");
  await user().click(within(alert).getByRole("button", { name: "Bring the project back" }));
  expect(opened).toHaveBeenCalledWith("p-walkthrough", { quick: true });
  expect(await screen.findByRole("menubar", { name: "Editor" })).toBeInTheDocument();
  expect(screen.queryByRole("heading", { name: "Tomada ran into a problem" })).toBeNull();
});

it("starts the app again when the app itself fails", async () => {
  const restart = vi.fn();
  const Broken = () => {
    throw new Error("no");
  };
  render(
    <AppBoundary restart={restart}>
      <Broken />
    </AppBoundary>,
  );
  // No more than is known: nothing here says that edits are saved, or that the project comes back by itself.
  expect(screen.getByRole("alert")).toHaveTextContent("Start again, then open your project from the list. Everything saved in it is still there.");
  expect(screen.getByRole("alert")).not.toHaveTextContent(/your edits are saved|where you were/i);
  await user().click(screen.getByRole("button", { name: "Start again" }));
  expect(restart).toHaveBeenCalled();
});

it("goes to the projects from there, and says why when the project can't be brought back", async () => {
  const client = new FixtureClient();
  const project = await client.openProject("p-walkthrough");
  show(client, { project: { ...project, name: {} as string } });
  client.openProject = async () => Promise.reject(new Error("The disk is gone."));
  await user().click(await screen.findByRole("button", { name: "Bring the project back" }));
  expect(await screen.findByText(/didn't open again/)).toBeInTheDocument();
  expect(screen.queryByRole("menubar", { name: "Editor" })).toBeNull();
});

it("says edits are saved only when they are, and lets a failed panel draw another project", async () => {
  const client = new FixtureClient();
  Object.assign(client, { mode: "engine" });
  const project = await client.openProject("p-walkthrough");
  const bad = { ...project.media[0]!, id: "bad", duration: 1n as unknown as number };
  const store = createEditorStore(client, { screen: "editor", project: { ...project, media: [bad] }, saveState: { kind: "unsaved" } });
  render(
    <StoreContext.Provider value={store}>
      <PanelBoundary name="Media">
        <MediaPanel />
      </PanelBoundary>
    </StoreContext.Provider>,
  );
  const failed = () => document.querySelector<HTMLElement>("[data-panel-failed]");
  expect(failed()).toHaveTextContent("Your last edit may not be saved yet.");
  expect(failed()).not.toHaveTextContent("Your edits are saved");
  act(() => store.setState({ project: { ...project, id: "another" } }));
  expect(failed()).toBeNull();
  expect(screen.getByRole("listbox", { name: "All media" })).toBeInTheDocument();
});
