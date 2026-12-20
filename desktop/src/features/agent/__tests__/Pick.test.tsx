import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, selectActiveChat, StoreContext } from "../../../state/store";
import { AgentHeaderActions, AgentPanel } from "../AgentPanel";

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  const user = userEvent.setup({ delay: null });
  render(
    <StoreContext.Provider value={store}>
      <AgentHeaderActions />
      <AgentPanel />
    </StoreContext.Provider>,
  );
  const draft = () => screen.getByRole("textbox", { name: "Request" }) as HTMLTextAreaElement;
  const atButton = () => screen.getByRole("button", { name: /Point at a clip or range|Picking on the timeline/ });
  return { store, user, draft, atButton };
}

const productClip = { kind: "clip", clipId: "c-product", label: "product.mp4", trackRef: "V2", start: 360, end: 600 } as const;

vi.setConfig({ testTimeout: 20_000 });

describe("Pick on timeline (composer)", () => {
  it("arms picking from the @ list, keeping the bare @ and dropping the query", async () => {
    const { store, user, draft, atButton } = await setup();
    await user.type(draft(), "Cut the pause in @pi");
    const pick = within(screen.getByRole("listbox", { name: "Mention" })).getByRole("option", { name: "Pick on timeline" });
    await user.click(pick);

    expect(store.getState().picking).toEqual({ chatId: store.getState().activeChatId });
    expect(draft().value).toBe("Cut the pause in @");
    expect(screen.queryByRole("listbox", { name: "Mention" })).not.toBeInTheDocument();
    expect(atButton()).toHaveAttribute("aria-pressed", "true");
    expect(atButton().className).toMatch(/toolActive/);
    expect(draft()).toHaveFocus();
    expect(draft()).not.toHaveAttribute("readonly");
    expect(screen.getByTestId("pick-status")).toHaveTextContent(/Esc to cancel/);
  });

  it("reaches Pick on timeline with the keyboard", async () => {
    const { store, user, draft } = await setup();
    await user.type(draft(), "Fade @");
    await user.keyboard("{ArrowUp}");
    expect(draft().getAttribute("aria-activedescendant")).toMatch(/-pick$/);
    await user.keyboard("{Enter}");
    expect(store.getState().picking).not.toBeNull();
    expect(draft().value).toBe("Fade @");
  });

  it("Esc in the draft cancels picking, keeps the draft and the caret", async () => {
    const { store, user, draft, atButton } = await setup();
    await user.type(draft(), "Trim @");
    await user.click(screen.getByRole("option", { name: "Pick on timeline" }));
    await user.type(draft(), " now");
    expect(draft().value).toBe("Trim @ now");
    expect(selectActiveChat(store.getState())!.draftReferences).toHaveLength(0);

    await user.keyboard("{Escape}");
    expect(store.getState().picking).toBeNull();
    expect(draft().value).toBe("Trim @ now");
    expect(draft()).toHaveFocus();
    expect(draft().selectionStart).toBe("Trim @ now".length);
    expect(atButton()).toHaveAttribute("aria-pressed", "false");
    expect(screen.getByTestId("pick-status")).toHaveTextContent("Picking cancelled");
  });

  it("a completed pick replaces the @ with a chip and refocuses the draft", async () => {
    const { store, user, draft } = await setup();
    await user.type(draft(), "Match the pace of @");
    await user.click(screen.getByRole("option", { name: "Pick on timeline" }));
    // The timeline takes focus while the user picks.
    draft().blur();
    act(() => store.getState().completePick(productClip));

    const refs = selectActiveChat(store.getState())!.draftReferences;
    expect(refs.map((r) => r.target)).toEqual([productClip]);
    expect(within(screen.getByRole("list", { name: "References" })).getByText("product.mp4 · 0:12–0:20")).toBeInTheDocument();
    expect(draft().value).toBe("Match the pace of ");
    expect(draft()).toHaveFocus();
    expect(draft().selectionStart).toBe("Match the pace of ".length);
    expect(screen.getByTestId("pick-status")).toHaveTextContent("Added product.mp4 · 0:12–0:20");
    expect(store.getState().selectedClipIds).toEqual([]);
  });

  it("labels picked tracks and ranges", async () => {
    const { store, user, draft } = await setup();
    await user.type(draft(), "@");
    await user.click(screen.getByRole("option", { name: "Pick on timeline" }));
    act(() => store.getState().completePick({ kind: "track", trackId: "t-v2", label: "V2" }));
    expect(screen.getByTestId("pick-status")).toHaveTextContent("Added V2, whole track");
    expect(draft().value).toBe("");

    await user.type(draft(), "Cut @");
    await user.click(screen.getByRole("option", { name: "Pick on timeline" }));
    act(() => store.getState().completePick({ kind: "range", start: 330, end: 420, label: "0:11–0:14" }));
    expect(screen.getByTestId("pick-status")).toHaveTextContent("Added 0:11–0:14");
    const chips = within(screen.getByRole("list", { name: "References" })).getAllByRole("listitem");
    expect(chips.map((c) => c.textContent)).toEqual(["V2, whole track", "0:11–0:14"]);
    expect(chips[1]!.querySelector("svg")?.getAttribute("class")).toMatch(/clock/);
  });

  it("the @ button cancels while picking and sending cancels first", async () => {
    const { store, user, draft, atButton } = await setup();
    await user.type(draft(), "Go @");
    await user.click(screen.getByRole("option", { name: "Pick on timeline" }));
    await user.click(atButton());
    expect(store.getState().picking).toBeNull();
    expect(draft().value).toBe("Go @");

    await user.type(draft(), "x");
    act(() => store.getState().startPick());
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(store.getState().picking).toBeNull();
  });

  it("switching chats ends picking and the indicator only shows for the picking chat", async () => {
    const { store, user, draft, atButton } = await setup();
    const first = store.getState().activeChatId!;
    await user.type(draft(), "@");
    await user.click(screen.getByRole("option", { name: "Pick on timeline" }));
    expect(atButton()).toHaveAttribute("aria-pressed", "true");

    await user.click(screen.getByRole("button", { name: "New chat" }));
    expect(store.getState().picking).toBeNull();
    expect(atButton()).toHaveAttribute("aria-pressed", "false");

    // Picking state that belongs to another chat never shows here.
    act(() => store.setState({ picking: { chatId: first } }));
    expect(atButton()).toHaveAttribute("aria-pressed", "false");
  });
});
