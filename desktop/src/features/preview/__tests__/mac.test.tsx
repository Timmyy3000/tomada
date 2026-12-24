import { render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Viewer } from "../../viewer/Viewer";
import { openPreview, usePreview } from "../store";

vi.mock("../../../platform", async (real) => ({ ...(await real<typeof import("../../../platform")>()), isMac: true }));

it("is not offered on a Mac yet, nor opened by anything else", async () => {
  const open = vi.spyOn(window, "open").mockReturnValue(null);
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Viewer />
    </StoreContext.Provider>,
  );
  expect(screen.getByRole("button", { name: "Mute preview" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Floating preview" })).toBeNull();
  await openPreview({ width: 1920, height: 1080 });
  expect(open).not.toHaveBeenCalled();
  expect(usePreview.getState()).toMatchObject({ small: null, opening: false });
});
