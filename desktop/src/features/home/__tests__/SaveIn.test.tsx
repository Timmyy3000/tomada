import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { FolderProblem } from "../../../adapter/client";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Home } from "../Home";

const FILMS = "E:\\Films";
let picks: (string | null | Error)[] = [];
let problem: (folder: string, name: string) => FolderProblem | null = () => null;

/** The demo client with the folders of the desktop app. */
class WithFolders extends FixtureClient {
  pickProjectFolder = vi.fn(async () => {
    const next = picks.shift()!;
    if (next instanceof Error) throw next;
    return next;
  });
  folderProblem = vi.fn(async (folder: string, name: string) => problem(folder, name));
  useForNewProjects = vi.fn(async () => {});
}

async function dialog() {
  const user = userEvent.setup();
  const client = new WithFolders();
  const made = vi.spyOn(client, "createProject");
  const store = createEditorStore(client);
  void store.getState().loadHome();
  render(
    <StoreContext.Provider value={store}>
      <Home />
    </StoreContext.Provider>,
  );
  await screen.findByText("Launch teaser");
  await user.click(screen.getByRole("button", { name: "New project" }));
  const box = within(screen.getByRole("dialog", { name: "New project" }));
  return { user, client, made, store, box, choose: () => user.click(box.getByRole("button", { name: "Choose folder…" })), create: () => user.click(box.getByRole("button", { name: "Create project" })) };
}

describe("Save in", () => {
  beforeEach(() => {
    picks = [];
    problem = () => null;
  });

  it("says where a project goes, and a folder chosen counts for this project only", async () => {
    const { client, made, box, choose, create } = await dialog();
    const place = box.getByRole("group", { name: "Save in" });
    expect(place).toHaveTextContent("Tomada");
    expect(box.getByText("~/Tomada")).toBeInTheDocument();
    expect(box.queryByRole("checkbox")).toBeNull();
    picks = [FILMS];
    await choose();
    expect(place).toHaveTextContent("Films");
    expect(box.getByText(FILMS)).toBeInTheDocument();
    expect(box.getByRole("checkbox", { name: "Use this folder for new projects too" })).not.toBeChecked();
    await create();
    await waitFor(() => expect(made).toHaveBeenCalledWith(expect.objectContaining({ name: "Untitled project", folder: FILMS })));
    expect(client.useForNewProjects).not.toHaveBeenCalled();
  });

  it("uses it for new projects too when told to, once the project is there", async () => {
    const { user, client, store, box, choose, create } = await dialog();
    picks = [FILMS];
    await choose();
    await user.click(box.getByRole("checkbox"));
    expect(client.useForNewProjects).not.toHaveBeenCalled();
    await create();
    await waitFor(() => expect(client.useForNewProjects).toHaveBeenCalledWith(FILMS));
    expect(store.getState().screen).toBe("editor");
  });

  it("changes nothing when the picker is cancelled, and says why a folder was refused", async () => {
    const { user, box, choose } = await dialog();
    await user.clear(box.getByLabelText("Name"));
    await user.type(box.getByLabelText("Name"), "Ad");
    picks = [null, new Error("Tomada can't use E:\\, because it would reach everything there."), FILMS];
    await choose();
    expect(box.getByText("~/Tomada")).toBeInTheDocument();
    await choose();
    expect(await box.findByRole("alert")).toHaveTextContent("Tomada can't use E:\\");
    await choose();
    expect(box.queryByRole("alert")).toBeNull();
    expect(box.getByText(FILMS)).toBeInTheDocument();
    expect(box.getByLabelText("Name")).toHaveValue("Ad");
  });

  it("says a name is taken before Create, and not of the name nobody typed", async () => {
    problem = (folder, name) => (folder !== FILMS && (name === "Ad" || name === "Untitled project") ? "taken" : null);
    const { user, client, made, box, choose, create } = await dialog();
    await waitFor(() => expect(client.folderProblem).toHaveBeenCalled());
    expect(box.queryByRole("alert")).toBeNull();
    // Create is told all the same.
    await create();
    expect(await box.findByRole("alert")).toHaveTextContent("“Untitled project” is in this folder already.");
    await user.clear(box.getByLabelText("Name"));
    await user.type(box.getByLabelText("Name"), "Ad");
    await waitFor(() => expect(box.getByRole("alert")).toHaveTextContent("“Ad” is in this folder already. Choose another name or another folder."));
    await create();
    await waitFor(() => expect(box.getByRole("button", { name: "Choose folder…" })).toHaveFocus());
    expect(made).not.toHaveBeenCalled();
    picks = [FILMS];
    await choose();
    await create();
    await waitFor(() => expect(made).toHaveBeenCalledWith(expect.objectContaining({ name: "Ad", folder: FILMS })));
  });

  it.each([
    ["unwritable", "Tomada can’t save in this folder. Choose another one."],
    ["gone", "This folder isn’t there any more. Choose another one."],
  ] as const)("says at once when the folder is %s", async (why, words) => {
    problem = () => why;
    const { box } = await dialog();
    expect(await box.findByRole("alert")).toHaveTextContent(words);
    expect(box.getByLabelText("Name")).toHaveValue("Untitled project");
  });

  it("asks before a chosen folder is thrown away", async () => {
    const { user, choose } = await dialog();
    picks = [FILMS];
    await choose();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("alertdialog", { name: "Discard new project?" })).toBeInTheDocument();
  });
});
