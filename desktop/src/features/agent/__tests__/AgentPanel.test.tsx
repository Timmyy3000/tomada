import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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
  return { store, user, draft: () => screen.getByRole("textbox", { name: "Request" }) as HTMLTextAreaElement };
}

/** Clip, track and range rows of the @ list, without the "Pick on timeline" row. */
const mentionOptions = () => within(screen.getByRole("group", { name: "Clips, tracks and ranges" })).getAllByRole("option");

// Shared checkout runs several suites at once; keep slow machines from timing out.
vi.setConfig({ testTimeout: 20_000 });

describe("Agent panel", () => {
  it("keeps each chat's draft across new chat and switching", async () => {
    const { store, user, draft } = await setup();
    const first = store.getState().activeChatId;
    await user.type(draft(), "Tighten the intro");
    await user.click(screen.getByRole("button", { name: "New chat" }));
    expect(store.getState().activeChatId).not.toBe(first);
    expect(draft().value).toBe("");
    expect(store.getState().chats.find((c) => c.id === first)?.draft).toBe("Tighten the intro");

    await user.click(screen.getByRole("button", { name: "Previous chats" }));
    const list = screen.getByRole("listbox", { name: "Chats in this project" });
    const old = within(list)
      .getAllByRole("option")
      .find((o) => !o.textContent?.includes("New chat 2"))!;
    expect(old).toHaveTextContent("Draft");
    await user.click(old);
    expect(store.getState().activeChatId).toBe(first);
    expect(draft().value).toBe("Tighten the intro");
  });

  it("searches previous chats and picks with the keyboard", async () => {
    const { store, user } = await setup();
    const first = store.getState().activeChatId!;
    act(() => store.getState().renameChat(first, "Product intro"));
    await user.click(screen.getByRole("button", { name: "New chat" }));
    await user.click(screen.getByRole("button", { name: "Previous chats" }));
    await user.type(screen.getByRole("combobox", { name: "Search chats" }), "intro");
    expect(screen.getAllByRole("option")).toHaveLength(1);
    await user.keyboard("{Enter}");
    expect(store.getState().activeChatId).toBe(first);
    expect(screen.queryByRole("listbox", { name: "Chats in this project" })).not.toBeInTheDocument();
  });

  it("renames the chat inline", async () => {
    const { store, user } = await setup();
    await user.click(screen.getByRole("button", { name: "Chat options" }));
    await user.click(screen.getByRole("menuitem", { name: "Rename" }));
    const input = screen.getByRole("textbox", { name: "Chat name" });
    await user.clear(input);
    await user.type(input, "Launch cut{Enter}");
    expect(selectActiveChat(store.getState())?.title).toBe("Launch cut");
    expect(screen.getByRole("heading", { name: "Launch cut" })).toBeInTheDocument();
  });

  it("shows an honest demo notice", async () => {
    await setup();
    expect(screen.getByRole("note")).toHaveTextContent("Demo mode. No agent is connected, so requests aren't sent.");
  });

  it("selects a model from its popover and hides effort when unsupported", async () => {
    const { store, user } = await setup();
    const model = screen.getByRole("button", { name: /^Model:/ });
    expect(model).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByRole("button", { name: /^Effort:/ })).toHaveTextContent("High");

    await user.click(model);
    expect(model).toHaveAttribute("aria-expanded", "true");
    await user.click(screen.getByRole("menuitemradio", { name: /Claude Sonnet/ }));
    expect(store.getState().modelId).toBe("claude-sonnet");
    expect(screen.queryByRole("menu", { name: "Model" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Model:/ })).toHaveTextContent("Claude Sonnet");

    await user.click(screen.getByRole("button", { name: /^Model:/ }));
    await user.click(screen.getByRole("menuitemradio", { name: /Fast local model/ }));
    expect(screen.queryByRole("button", { name: /^Effort:/ })).not.toBeInTheDocument();
  });

  it("filters clips with @, adds a chip on Enter, and closes on Escape", async () => {
    const { store, user, draft } = await setup();
    await user.type(draft(), "Match @product.");
    const options = mentionOptions();
    expect(options).toHaveLength(1);
    expect(options[0]).toHaveTextContent("product.mp4");
    expect(options[0]).toHaveTextContent("0:12–0:20");
    await user.keyboard("{Enter}");

    expect(screen.queryByRole("listbox", { name: "Mention" })).not.toBeInTheDocument();
    expect(draft().value).toBe("Match ");
    const refs = selectActiveChat(store.getState())!.draftReferences;
    expect(refs.map((r) => r.target)).toEqual([{ kind: "clip", clipId: "c-product", label: "product.mp4", trackRef: "V2", start: 360, end: 600 }]);
    expect(screen.getByRole("button", { name: "Remove product.mp4" })).toBeInTheDocument();
    expect(draft()).toHaveAttribute("placeholder", "Add to this request");

    const frameBefore = store.getState().frame;
    await user.type(draft(), "@inter");
    expect(mentionOptions()).toHaveLength(2); // V1 and A1 occurrences
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox", { name: "Mention" })).not.toBeInTheDocument();
    expect(draft().value).toBe("Match @inter");
    expect(store.getState().frame).toBe(frameBefore);
    expect(store.getState().selectedClipIds).toEqual([]);
  });

  it("turns a typed @0:11-0:14 into a range reference", async () => {
    const { store, user, draft } = await setup();
    await user.type(draft(), "Cut the pause in @0:11-0:14");
    const [option] = mentionOptions();
    expect(option).toHaveTextContent("Range, 3 s");
    expect(option).toHaveTextContent("0:11–0:14");
    await user.keyboard("{Tab}");
    expect(selectActiveChat(store.getState())!.draftReferences[0]!.target).toEqual({ kind: "range", start: 330, end: 420, label: "0:11–0:14" });
    expect(draft().value).toBe("Cut the pause in ");
  });

  it("freezes references on send and shows the not-sent reason honestly", async () => {
    const { store, user, draft } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await user.click(screen.getByRole("button", { name: /Add selection/ }));
    expect(screen.queryByRole("button", { name: /Add selection/ })).not.toBeInTheDocument();
    await user.type(draft(), "Fade this in{Enter}");

    await waitFor(() => expect(screen.getByText("Not sent")).toBeInTheDocument(), { timeout: 5000 });
    act(() => store.getState().selectClips(["c-beach"]));
    const msg = selectActiveChat(store.getState())!.messages[0]!;
    expect(msg.references.map((r) => r.target)).toMatchObject([{ kind: "clip", clipId: "c-product" }]);
    expect(msg.delivery).toBe("not-sent");

    const log = screen.getByRole("log", { name: "Conversation" });
    // The conversation is real content: it stays selectable while the chrome isn't.
    expect(log).toHaveClass("selectable");
    expect(within(log).getByText("Fade this in")).toBeInTheDocument();
    expect(within(log).getByText("product.mp4 · 0:12–0:20")).toBeInTheDocument();
    expect(within(log).getByRole("status")).toHaveTextContent(/Demo mode has no agent connected/);
    expect(selectActiveChat(store.getState())!.messages.some((m) => m.role === "agent")).toBe(false);
    expect(draft().value).toBe("");
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
  });

  it("suggestions only fill the draft", async () => {
    const { store, user, draft } = await setup();
    await user.click(screen.getByRole("button", { name: "Plan a walkthrough" }));
    expect(draft().value).toBe("Plan a walkthrough");
    expect(selectActiveChat(store.getState())!.messages).toHaveLength(0);
  });

  it("adds a dropped clip reference without touching the cut or the draft", async () => {
    const { store, user, draft } = await setup();
    await user.type(draft(), "Shorten ");
    const before = store.getState().project!.sequence;
    const data = new Map<string, string>([
      ["application/x-tomada-reference", JSON.stringify({ kind: "track", trackId: "t-v2", label: "V2" })],
    ]);
    const dataTransfer = { types: [...data.keys()], getData: (k: string) => data.get(k) ?? "", dropEffect: "none" };
    const composer = screen.getByTestId("composer");
    fireEvent.dragOver(composer, { dataTransfer });
    expect(composer.className).toMatch(/dropCue/);
    fireEvent.drop(composer, { dataTransfer });
    expect(selectActiveChat(store.getState())!.draftReferences[0]!.target).toEqual({ kind: "track", trackId: "t-v2", label: "V2" });
    expect(draft().value).toBe("Shorten ");
    expect(store.getState().project!.sequence).toBe(before);
  });
});
