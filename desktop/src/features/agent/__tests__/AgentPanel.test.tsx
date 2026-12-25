import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { moveTo, pressItem, releaseAt } from "../../../test/itemDrag";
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

  it("renames the open chat in the list, from its menu or the menu key", async () => {
    const { store, user } = await setup();
    const name = () => selectActiveChat(store.getState())?.title;
    await user.click(screen.getByRole("button", { name: "Previous chats" }));
    await user.click(screen.getByRole("button", { name: "Chat options" }));
    await user.click(screen.getByRole("menuitem", { name: "Rename" }));
    const input = screen.getByRole("textbox", { name: "Chat name" });
    await user.clear(input);
    await user.type(input, "Launch cut{Enter}");
    expect(name()).toBe("Launch cut");
    expect(screen.getByRole("option", { name: /Launch cut/ })).toBeInTheDocument();
    expect(screen.getByRole("combobox", { name: "Search chats" })).toHaveFocus();

    await user.keyboard("{ContextMenu}");
    expect(screen.getByRole("menuitem", { name: "Rename" })).toHaveFocus();
    await user.keyboard("{Enter}");
    await user.type(screen.getByRole("textbox", { name: "Chat name" }), "Never{Escape}");
    expect(name()).toBe("Launch cut");
    // Only the name's field closed; a press outside keeps what was typed.
    await user.keyboard("{ContextMenu}{Enter}");
    await user.clear(screen.getByRole("textbox", { name: "Chat name" }));
    await user.type(screen.getByRole("textbox", { name: "Chat name" }), "Second cut");
    await user.click(document.body);
    expect(name()).toBe("Second cut");
    expect(screen.queryByRole("combobox", { name: "Search chats" })).not.toBeInTheDocument();
  });

  it("shows an honest demo notice", async () => {
    await setup();
    expect(screen.getByRole("note")).toHaveTextContent("Demo mode. The chat isn’t set up, so requests aren’t sent.");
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
    expect(screen.getByRole("button", { name: "Model: Claude Sonnet" })).toHaveTextContent(/^Claude Sonnet$/);

    await user.click(screen.getByRole("button", { name: /^Model:/ }));
    await user.click(screen.getByRole("menuitemradio", { name: /Fast local model/ }));
    expect(screen.queryByRole("button", { name: /^Effort:/ })).not.toBeInTheDocument();
  });

  it("groups the exact models by provider, moves through them by keyboard, and names the exact one chosen", async () => {
    const { store, user } = await setup();
    const many = Array.from({ length: 12 }, (_, i) => ({ id: `codex:gpt-${i}`, label: `GPT ${i}`, provider: "Codex", efforts: ["low", "xhigh"], defaultEffort: "low" }));
    act(() =>
      store.setState({
        connection: {
          status: "connected",
          installed: { claude: true, codex: true },
          models: [
            { id: "claude:default", label: "Default", detail: "claude-opus-5-6", provider: "Claude Code", efforts: [], isDefault: true },
            { id: "claude:claude-opus-5-6", label: "Claude Opus 5.6", detail: "claude-opus-5-6", provider: "Claude Code", efforts: ["low", "xhigh"] },
            ...many,
          ],
        },
        modelLists: { claude: "failed", codex: "ready" },
        modelId: "claude:default",
        effort: null,
      }),
    );
    const button = () => screen.getByRole("button", { name: /^Model:/ });
    expect(button()).toHaveTextContent(/^Claude Opus 5\.6$/); // what the default is now
    expect(screen.queryByRole("button", { name: /^Effort:/ })).toBeNull();
    await user.click(button());
    const claude = screen.getByRole("group", { name: "Claude Code" });
    expect(within(claude).getAllByRole("menuitemradio").map((r) => r.textContent)).toEqual(["DefaultOpus 5.6", "Opus 5.6"]);
    // The maker is said once, by its group's name: no logo stands beside a model.
    for (const row of screen.getAllByRole("menuitemradio")) expect(row.querySelector("svg:not(.lucide)")).toBeNull();
    expect(within(claude).getByRole("menuitemradio", { name: "Claude Opus 5.6" })).toHaveAttribute("title", "claude-opus-5-6");
    expect(within(claude).getByRole("status")).toHaveTextContent("Couldn’t get the model list.");
    expect(within(screen.getByRole("group", { name: "Codex" })).getAllByRole("menuitemradio")).toHaveLength(12);
    // Across the groups: End is the last model of the last provider, and Down from it comes round to the first.
    await user.keyboard("{End}");
    expect(screen.getByRole("menuitemradio", { name: "GPT 11" })).toHaveFocus();
    await user.keyboard("{ArrowDown}{ArrowDown}{Enter}");
    expect(store.getState().modelId).toBe("claude:claude-opus-5-6");
    expect(button()).toHaveTextContent(/^Claude Opus 5\.6$/);
    expect(button()).toHaveAccessibleName("Model: Claude Opus 5.6");
    expect(button()).toHaveAttribute("title", "claude-opus-5-6"); // the exact one, to read
    // Claude doesn't say what it runs at, so its own default can be chosen again.
    await user.click(screen.getByRole("button", { name: "Effort: Default" }));
    const efforts = within(screen.getByRole("radiogroup", { name: "Effort" })).getAllByRole("radio");
    expect(efforts.map((r) => r.textContent)).toEqual(["Default", "Low", "Extra high"]);
    expect(efforts[0]).toHaveFocus();
    await user.click(screen.getByRole("radio", { name: "Extra high" }));
    expect(store.getState().effort).toBe("xhigh");
  });

  it("filters clips with @, adds a chip on Enter, and closes on Escape", async () => {
    const { store, user, draft } = await setup();
    await user.type(draft(), "Match @product.");
    const options = mentionOptions();
    expect(options).toHaveLength(1);
    expect(options[0]).toHaveTextContent("product.mp4");
    expect(options[0]).toHaveTextContent("0:12 to 0:20");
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

  it("keeps the marked row of the @ list in view, also where scrolling answers with a promise", async () => {
    const seen: Element[] = [];
    Element.prototype.scrollIntoView = function (this: Element) {
      seen.push(this);
      return Promise.resolve() as unknown as void;
    };
    try {
      const { user, draft } = await setup();
      await user.type(draft(), "@");
      await user.keyboard("{ArrowDown}");
      expect(seen.at(-1)).toBe(mentionOptions()[1]);
      await user.keyboard("{Escape}");
      expect(draft()).toHaveValue("@");
    } finally {
      delete (Element.prototype as { scrollIntoView?: unknown }).scrollIntoView;
    }
  });

  it("turns a typed @0:11-0:14 into a range reference", async () => {
    const { store, user, draft } = await setup();
    await user.type(draft(), "Cut the pause in @0:11-0:14");
    const [option] = mentionOptions();
    expect(option).toHaveTextContent("Range, 3 s");
    expect(option).toHaveTextContent("0:11 to 0:14");
    await user.keyboard("{Tab}");
    expect(selectActiveChat(store.getState())!.draftReferences[0]!.target).toEqual({ kind: "range", start: 330, end: 420, label: "0:11–0:14" });
    expect(draft().value).toBe("Cut the pause in ");
  });

  it("freezes references on send and shows the not-sent reason honestly", async () => {
    const { store, user, draft } = await setup();
    act(() => store.getState().selectClips(["c-product"]));
    await user.click(screen.getByRole("button", { name: "Add product.mp4, 0:12" }));
    expect(screen.queryByRole("button", { name: "Add product.mp4, 0:12" })).not.toBeInTheDocument();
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
    expect(within(log).getByText("product.mp4, 0:12 to 0:20")).toBeInTheDocument();
    expect(within(log).getByRole("status")).toHaveTextContent(/Demo mode has no agent connected/);
    expect(selectActiveChat(store.getState())!.messages.some((m) => m.role === "agent")).toBe(false);
    expect(draft().value).toBe("");
    expect(screen.getByRole("button", { name: "Send" })).toBeDisabled();
  });

  it("suggestions only fill the draft", async () => {
    const { store, user, draft } = await setup();
    await user.click(screen.getByRole("button", { name: "Tighten the first ten seconds" }));
    expect(draft().value).toBe("Tighten the first ten seconds");
    expect(selectActiveChat(store.getState())!.messages).toHaveLength(0);
  });

  it("adds a dropped clip reference without touching the cut or the draft", async () => {
    const { store, user, draft } = await setup();
    await user.type(draft(), "Shorten ");
    const before = store.getState().project!.sequence;
    const composer = screen.getByTestId("composer");
    pressItem({ kind: "reference", target: { kind: "track", trackId: "t-v2", label: "V2" } });
    moveTo(composer, 20);
    expect(composer.className).toMatch(/dropCue/);
    await releaseAt(composer, 20);
    expect(composer.className).not.toMatch(/dropCue/);
    expect(selectActiveChat(store.getState())!.draftReferences[0]!.target).toEqual({ kind: "track", trackId: "t-v2", label: "V2" });
    expect(draft().value).toBe("Shorten ");
    expect(store.getState().project!.sequence).toBe(before);
  });
});
