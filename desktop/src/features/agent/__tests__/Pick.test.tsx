import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { ReferenceTarget } from "../../../domain/types";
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
    const pick = within(screen.getByRole("listbox", { name: "Mention" })).getByRole("option", { name: "Pick on the timeline" });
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
    await user.click(screen.getByRole("option", { name: "Pick on the timeline" }));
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
    await user.click(screen.getByRole("option", { name: "Pick on the timeline" }));
    // The timeline takes focus while the user picks.
    draft().blur();
    act(() => store.getState().completePick(productClip));

    const refs = selectActiveChat(store.getState())!.draftReferences;
    expect(refs.map((r) => r.target)).toEqual([productClip]);
    expect(within(screen.getByRole("list", { name: "References" })).getByText("product.mp4, 0:12")).toBeInTheDocument();
    expect(draft().value).toBe("Match the pace of ");
    expect(draft()).toHaveFocus();
    expect(draft().selectionStart).toBe("Match the pace of ".length);
    expect(screen.getByTestId("pick-status")).toHaveTextContent("Added product.mp4, 0:12 to 0:20");
    expect(store.getState().selectedClipIds).toEqual([]);
  });

  it("labels picked tracks and ranges", async () => {
    const { store, user, draft } = await setup();
    await user.type(draft(), "@");
    await user.click(screen.getByRole("option", { name: "Pick on the timeline" }));
    act(() => store.getState().completePick({ kind: "track", trackId: "t-v2", label: "V2" }));
    expect(screen.getByTestId("pick-status")).toHaveTextContent("Added V2, whole track");
    expect(draft().value).toBe("");

    await user.type(draft(), "Cut @");
    await user.click(screen.getByRole("option", { name: "Pick on the timeline" }));
    act(() => store.getState().completePick({ kind: "range", start: 330, end: 420, label: "0:11–0:14" }));
    expect(screen.getByTestId("pick-status")).toHaveTextContent("Added 0:11 to 0:14");
    const chips = within(screen.getByRole("list", { name: "References" })).getAllByRole("listitem");
    expect(chips.map((c) => c.textContent)).toEqual(["V2, whole track", "0:11 to 0:14"]);
    expect(chips[1]!.querySelector("svg")?.getAttribute("class")).toMatch(/clock/);
  });

  it("shows a picked group, graphic or caption by its name, and where it starts", async () => {
    const { store, user, draft } = await setup();
    const word = { id: "line-we-1", words: "We", start: 30, end: 100 };
    const targets: ReferenceTarget[] = [
      { kind: "layers", label: "We are", start: 30, end: 100, layers: [word] },
      { kind: "layers", label: "Shade", start: 60, end: 100, layers: [{ id: "shade-1", start: 60, end: 100 }] },
      { kind: "captions", cueId: "q1", label: "First pour", start: 90, end: 120 },
    ];
    for (const target of targets) {
      await user.type(draft(), "@");
      await user.click(screen.getByRole("option", { name: "Pick on the timeline" }));
      act(() => store.getState().completePick(target));
      expect(draft()).toHaveFocus();
    }
    const chips = within(screen.getByRole("list", { name: "References" })).getAllByRole("listitem");
    expect(chips.map((c) => c.textContent)).toEqual(["We are, 0:01", "Shade, 0:02", "First pour, 0:03"]);
    expect(chips.map((c) => /lucide-(type|shapes|captions)/.exec(c.querySelector("svg")!.getAttribute("class")!)?.[1])).toEqual(["type", "shapes", "captions"]);
    expect(screen.getByRole("button", { name: "Remove We are" })).toBeInTheDocument();
  });

  it("the @ button cancels while picking and sending cancels first", async () => {
    const { store, user, draft, atButton } = await setup();
    await user.type(draft(), "Go @");
    await user.click(screen.getByRole("option", { name: "Pick on the timeline" }));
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
    await user.click(screen.getByRole("option", { name: "Pick on the timeline" }));
    expect(atButton()).toHaveAttribute("aria-pressed", "true");

    await user.click(screen.getByRole("button", { name: "New chat" }));
    expect(store.getState().picking).toBeNull();
    expect(atButton()).toHaveAttribute("aria-pressed", "false");

    // Picking state that belongs to another chat never shows here.
    act(() => store.setState({ picking: { chatId: first } }));
    expect(atButton()).toHaveAttribute("aria-pressed", "false");
  });
});

describe("Pick on timeline: duplicates and edits during a pick", () => {
  const arm = async (user: ReturnType<typeof userEvent.setup>, draft: () => HTMLTextAreaElement, text: string) => {
    await user.type(draft(), text);
    await user.click(screen.getByRole("option", { name: "Pick on the timeline" }));
  };

  it("says when the picked target is already attached, instead of 'cancelled'", async () => {
    const { store, user, draft } = await setup();
    act(() => store.getState().addReference({ id: "r0", target: productClip }));
    await arm(user, draft, "Tighten @");
    act(() => store.getState().completePick(productClip));

    expect(selectActiveChat(store.getState())!.draftReferences).toHaveLength(1);
    expect(store.getState().lastPick?.outcome).toBe("duplicate");
    expect(screen.getByTestId("pick-status")).toHaveTextContent("Already attached: product.mp4, 0:12 to 0:20");
    expect(screen.getByTestId("pick-status")).not.toHaveTextContent(/cancelled/i);
    // The existing chip stands in for the @, so no orphan is left behind.
    expect(draft().value).toBe("Tighten ");
    expect(draft()).toHaveFocus();
  });

  it("editing before the @ mid-pick shifts it; completion removes only that @", async () => {
    const { store, user, draft } = await setup();
    await arm(user, draft, "the pause @");
    // Move the caret to the start and type before the @.
    draft().setSelectionRange(0, 0);
    await user.type(draft(), "Cut ", { initialSelectionStart: 0, initialSelectionEnd: 0 });
    expect(draft().value).toBe("Cut the pause @");
    draft().blur();
    act(() => store.getState().completePick(productClip));

    expect(draft().value).toBe("Cut the pause ");
    expect(draft().value).not.toContain("@");
    expect(selectActiveChat(store.getState())!.draftReferences.map((r) => r.target)).toEqual([productClip]);
    expect(draft()).toHaveFocus();
  });

  it("if the user deletes the @ mid-pick, completion removes nothing else", async () => {
    const { store, user, draft } = await setup();
    await arm(user, draft, "Fade out @");
    await user.keyboard("{Backspace}");
    await user.type(draft(), "this @me");
    expect(draft().value).toBe("Fade out this @me");
    draft().blur();
    act(() => store.getState().completePick(productClip));

    // The typed "@me" isn't the arming @, so it stays exactly as typed.
    expect(draft().value).toBe("Fade out this @me");
    expect(selectActiveChat(store.getState())!.draftReferences).toHaveLength(1);
  });

  it("Esc after editing before the @ keeps every typed character", async () => {
    const { store, user, draft } = await setup();
    await arm(user, draft, "pause @");
    await user.type(draft(), "Cut the ", { initialSelectionStart: 0, initialSelectionEnd: 0 });
    await user.keyboard("{Escape}");
    expect(store.getState().picking).toBeNull();
    expect(draft().value).toBe("Cut the pause @");
    expect(draft()).toHaveFocus();
    expect(screen.getByTestId("pick-status")).toHaveTextContent("Picking cancelled");
  });
});
