import { act, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../../timeline/Timeline";
import type { Clip } from "../../../domain/types";
import { ClipFxBadge } from "../ClipFxBadge";

const clip: Clip = { id: "c", trackId: "t", assetId: "m", start: 0, sourceIn: 0, duration: 30 };

describe("clip fx badge (17B)", () => {
  it("shows while an effect is on, and not for no effects or bypassed ones only", () => {
    const { rerender } = render(<ClipFxBadge clip={clip} />);
    expect(screen.queryByText("fx")).toBeNull();
    rerender(<ClipFxBadge clip={{ ...clip, effects: [{ id: "fx1", effect: "blur", radius: 12, bypass: true }] }} />);
    expect(screen.queryByText("fx")).toBeNull();
    rerender(<ClipFxBadge clip={{ ...clip, effects: [{ id: "fx1", effect: "blur", radius: 12, bypass: true }, { id: "fx2", effect: "blur", radius: 4 }] }} />);
    expect(screen.getByText("fx")).toBeInTheDocument();
  });
});

describe("ClipFxBadge on the timeline", () => {
  it("names Blur on a wide clip once it is applied, and goes with Undo", async () => {
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    const clipEl = () => document.querySelector<HTMLElement>('[data-clip-id="c-product"]')!;
    expect(within(clipEl()).queryByText("Blur")).toBeNull();
    await act(() => store.getState().edit({ type: "addEffect", clipId: "c-product", effect: { id: "fx1", effect: "blur", radius: 12 } }, "Applied Blur"));
    expect(within(clipEl()).getByText("Blur")).toBeInTheDocument();
    await act(() => store.getState().undo());
    expect(within(clipEl()).queryByText("Blur")).toBeNull();
  });
});
