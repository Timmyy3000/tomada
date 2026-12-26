import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatProgram } from "../../../adapter/client";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { AgentPanel } from "../../agent/AgentPanel";
import { ChatSetupHost, SLOW_MS } from "../ChatSetup";
import { closeChatSetup, openChatSetup, useChatSetup, type SetupFrom } from "../store";

const NONE: ChatProgram = { installed: false, signedIn: null };
const HERE: ChatProgram = { installed: true, signedIn: false };
const READY: ChatProgram = { installed: true, signedIn: true };

/** What is on this computer, as it says it is. */
let programs: Record<"claude" | "codex", ChatProgram>;
let looks: number;

function setup(from?: SetupFrom) {
  const client = Object.assign(new FixtureClient(), { chatProgram: async (p: "claude" | "codex") => (looks++, programs[p]) });
  const store = createEditorStore(client);
  render(
    <StrictMode>
      <StoreContext.Provider value={store}>
        <ChatSetupHost />
      </StoreContext.Provider>
    </StrictMode>,
  );
  act(() => openChatSetup(from));
  return store;
}
const wait = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));
const press = (name: string) => act(async () => fireEvent.click(screen.getByRole("button", { name })));
const step = () => screen.getByRole("list", { name: "Steps" }).querySelector('[aria-current="step"]')?.textContent;

beforeEach(() => {
  localStorage.clear();
  vi.useFakeTimers();
  programs = { claude: NONE, codex: NONE };
  looks = 0;
});
afterEach(() => {
  act(closeChatSetup);
  vi.useRealTimers();
});

describe("Setting up the chat", () => {
  it("goes from the choice to ready, noticing each step by itself", async () => {
    const store = setup();
    await wait();
    fireEvent.click(screen.getByRole("radio", { name: /^Codex/ }));
    await press("Continue");
    expect(screen.getByRole("heading", { name: "Install Codex" })).toHaveFocus();
    expect(screen.getByRole("button", { name: "Continue" })).toBeDisabled();
    expect(screen.getByRole("status")).toHaveTextContent("Looking for Codex");

    // No name finds it in a new window, so the line says where it is.
    programs.codex = { ...HERE, run: '& "$env:LOCALAPPDATA\\codex.exe"' };
    await wait(2000);
    expect(screen.getByRole("status")).toHaveTextContent("Codex is installed.");
    await wait(1200);
    expect(screen.getByRole("heading", { name: "Sign in to ChatGPT" })).toHaveFocus();
    expect(screen.getByText('& "$env:LOCALAPPDATA\\codex.exe" login')).toBeInTheDocument();
    expect(store.getState().agentProviders.codex.connected).toBe(false);

    programs.codex = READY;
    await wait(2000);
    expect(screen.getByRole("heading", { name: "The chat is ready" })).toHaveFocus();
    expect(store.getState().agentProviders.codex).toEqual({ connected: true, signedOut: false });
    const before = looks;
    await wait(10_000);
    expect(looks).toBe(before);
    await press("Done");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it.each([
    ["claude", /^Claude/, "Once the old window is done, close it. If it says something about PATH, you can ignore that.", true],
    ["codex", /^Codex/, "If the old window asks “Start Codex now?”, press Enter. Then close it.", false],
  ] as const)("says what the installer's last words mean, only to who just installed %s", async (who, name, last, code) => {
    setup();
    await wait();
    fireEvent.click(screen.getByRole("radio", { name }));
    await press("Continue");
    expect(screen.queryByText(/the old window/)).toBeNull();
    programs[who] = HERE;
    await wait(2000 + 1200);
    expect(screen.getByText(/the old window/)).toHaveTextContent(last);
    expect(screen.queryByText(/Paste code here/) !== null).toBe(code);

    // Later, or for one that was there before, there is no such window.
    act(closeChatSetup);
    act(() => openChatSetup({ provider: who }));
    await wait();
    expect(step()).toMatch(/Sign in$/);
    expect(screen.queryByText(/the old window/)).toBeNull();
    expect(screen.queryByText(/Paste code here/) !== null).toBe(code);
  });

  it("speaks of no old window to who had it before, however late the first look answers", async () => {
    programs.claude = HERE;
    const client = Object.assign(new FixtureClient(), { chatProgram: (p: "claude" | "codex") => new Promise<ChatProgram>((r) => setTimeout(() => r(programs[p]), 3000)) });
    render(
      <StoreContext.Provider value={createEditorStore(client)}>
        <ChatSetupHost />
      </StoreContext.Provider>,
    );
    act(() => openChatSetup());
    await press("Continue");
    expect(step()).toMatch(/Install$/);
    await wait(10_000);
    expect(step()).toMatch(/Sign in$/);
    expect(screen.queryByText(/the old window/)).toBeNull();
  });

  it("still speaks of it to who went back while it was being noticed", async () => {
    setup();
    await wait();
    await press("Continue");
    await press("Back");
    programs.claude = HERE;
    await press("Continue");
    await wait(2000 + 1200);
    expect(step()).toMatch(/Sign in$/);
    expect(screen.getByText(/the old window/)).toBeInTheDocument();
  });

  it("passes over what is there already", async () => {
    programs.claude = READY;
    const store = setup();
    await wait();
    expect(screen.getByText("Ready")).toBeInTheDocument();
    await press("Continue");
    expect(screen.getByRole("heading", { name: "The chat is ready" })).toBeInTheDocument();
    expect(store.getState().agentProviders.claude.connected).toBe(true);
  });

  it("says what to do when it takes long, and still notices it", async () => {
    setup();
    await wait();
    await press("Continue");
    await wait(SLOW_MS + 4000);
    expect(screen.getByRole("status")).toHaveTextContent("Not there yet.");
    programs.claude = HERE;
    await wait(2000 + 1200);
    expect(screen.getByRole("heading", { name: "Sign in to Claude" })).toBeInTheDocument();
  });

  it("offers the other one to who has one, and to sign in again, which ends only when they say so", async () => {
    programs.claude = READY;
    const store = createEditorStore(Object.assign(new FixtureClient(), { chatProgram: async (p: "claude" | "codex") => (looks++, programs[p]) }));
    act(() => store.getState().setProviderConnected("claude", true));
    render(
      <StoreContext.Provider value={store}>
        <ChatSetupHost />
      </StoreContext.Provider>,
    );
    act(() => openChatSetup());
    await wait();
    expect(screen.getByRole("radio", { name: /^Codex/ })).toBeChecked();
    expect(screen.getByText(/The chat works with Claude\. Add the other one/)).toBeInTheDocument();
    expect(screen.getByText("Connected")).toBeInTheDocument();
    await press("Continue");
    expect(screen.getByRole("heading", { name: "Install Codex" })).toBeInTheDocument();

    await press("Back");
    fireEvent.click(screen.getByRole("radio", { name: /^Claude/ }));
    await press("Continue");
    await wait(10_000);
    expect(screen.getByRole("heading", { name: "Sign in to Claude again" })).toBeInTheDocument();
    expect(screen.getByText(/You’re signed in\. To use another account/)).toBeInTheDocument();
    expect(screen.queryByRole("status")).toBeNull();
    await press("Back");
    expect(screen.getByText("Connected")).toBeInTheDocument();
    await press("Continue");
    await press("Done");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(store.getState().agentProviders.claude).toEqual({ connected: true, signedOut: false });

    // Both.
    programs.codex = READY;
    act(() => store.getState().setProviderConnected("codex", true));
    act(() => openChatSetup());
    await wait();
    expect(screen.getByText(/The chat works with both/)).toBeInTheDocument();
    expect(screen.getAllByText("Connected")).toHaveLength(2);
  });

  it("doesn't call one working that has just refused the person, nor offer it to sign in again", async () => {
    programs.claude = READY;
    const store = createEditorStore(Object.assign(new FixtureClient(), { chatProgram: async (p: "claude" | "codex") => programs[p] }));
    act(() => store.getState().setProviderConnected("claude", true));
    render(
      <StoreContext.Provider value={store}>
        <ChatSetupHost />
      </StoreContext.Provider>,
    );
    act(() => openChatSetup({ provider: "claude", refused: "plan" }));
    await wait();
    await press("Back");
    expect(screen.getByText(/The chat works with one of these two/)).toBeInTheDocument();
    expect(screen.queryByText("Connected")).toBeNull();
    await press("Continue");
    expect(screen.getByRole("status")).toHaveTextContent("this account can’t use Claude Code");
  });

  it("leads an old one to its update, though it is in use", async () => {
    programs.claude = { installed: true, signedIn: null, old: true };
    const store = createEditorStore(Object.assign(new FixtureClient(), { chatProgram: async (p: "claude" | "codex") => programs[p] }));
    act(() => store.getState().setProviderConnected("claude", true));
    render(
      <StoreContext.Provider value={store}>
        <ChatSetupHost />
      </StoreContext.Provider>,
    );
    act(() => openChatSetup());
    await wait();
    fireEvent.click(screen.getByRole("radio", { name: /^Claude/ }));
    await press("Continue");
    expect(screen.getByRole("heading", { name: "Update Claude Code" })).toBeInTheDocument();
  });

  it("stops looking when it's closed", async () => {
    setup();
    await wait();
    await press("Continue");
    await press("Cancel");
    const before = looks;
    await wait(10_000);
    expect(looks).toBe(before);
  });

  it("copies the line", async () => {
    const writeText = vi.fn(async () => undefined);
    vi.stubGlobal("navigator", Object.assign(Object.create(navigator), { clipboard: { writeText } }));
    setup();
    await wait();
    await press("Continue");
    await press("Copy");
    expect(writeText).toHaveBeenCalledWith(expect.stringContaining("https://claude.ai/install."));
    expect(screen.getByRole("button", { name: "Copied" })).toBeInTheDocument();
    vi.unstubAllGlobals();
  });

  it("starts at the sign-in for one that refused, and isn't fooled by one that says it's signed in", async () => {
    programs.claude = READY;
    const store = setup({ provider: "claude", refused: "signIn" });
    await wait(5000);
    expect(step()).toMatch(/Sign in$/);
    expect(screen.getByRole("status")).toHaveTextContent("Anthropic refused it");
    await press("Done");
    expect(useChatSetup.getState().from).toBeNull();
    expect(store.getState().agentProviders.claude.connected).toBe(true);
  });

  it("doesn't say it was refused of one that was signed in to meanwhile", async () => {
    programs.claude = HERE;
    const store = setup();
    await act(() => store.getState().lookAt("claude"));
    act(closeChatSetup);
    programs.claude = READY;
    act(() => openChatSetup({ provider: "claude" }));
    await wait();
    expect(screen.getByRole("heading", { name: "The chat is ready" })).toBeInTheDocument();
  });

  it("lets someone go on whose Codex runs on a key of their own, which has nothing to sign in to", async () => {
    programs.codex = HERE;
    const store = setup();
    await wait();
    fireEvent.click(screen.getByRole("radio", { name: /^Codex/ }));
    await press("Continue");
    await press("Use it as it is");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(store.getState().agentProviders.codex).toEqual({ connected: true, signedOut: false });
  });

  it("updates a Claude Code from before it could be asked, then signs in", async () => {
    programs.claude = { installed: true, signedIn: null, run: "claude", old: true };
    setup();
    await wait();
    await press("Continue");
    expect(screen.getByRole("heading", { name: "Update Claude Code" })).toBeInTheDocument();
    expect(screen.getByText("claude update")).toBeInTheDocument();
    programs.claude = { ...HERE, run: "claude", old: false };
    await wait(2000);
    expect(screen.getByText("claude auth login")).toBeInTheDocument();
  });

  it("believes a sign-in that was made after the refusal", async () => {
    programs.claude = HERE;
    const store = setup();
    await act(() => store.getState().lookAt("claude"));
    act(closeChatSetup);
    programs.claude = READY;
    act(() => openChatSetup({ provider: "claude", refused: "signIn" }));
    await wait();
    expect(screen.getByRole("heading", { name: "The chat is ready" })).toBeInTheDocument();
  });

  it("goes back to installing for one that isn't there", async () => {
    setup({ provider: "codex" });
    await wait();
    expect(screen.getByRole("heading", { name: "Install Codex" })).toBeInTheDocument();
  });

  it("says that the plan doesn't include it, and lets another account be used", async () => {
    programs.claude = READY;
    setup({ provider: "claude", refused: "plan" });
    await wait(5000);
    expect(screen.getByRole("status")).toHaveTextContent("this account can’t use Claude Code");
    // Going back and on again doesn't make it ready.
    await press("Back");
    await press("Continue");
    expect(screen.getByRole("status")).toHaveTextContent("this account can’t use Claude Code");
    await press("Done");
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("A chat that isn't set up", () => {
  it("says what it's for and leads to the setup, empty or not", async () => {
    vi.useRealTimers();
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    store.setState({ connection: { status: "disconnected", models: [], installed: { claude: false, codex: false } } });
    store.getState().newChat();
    render(
      <StoreContext.Provider value={store}>
        <AgentPanel />
      </StoreContext.Provider>,
    );
    expect(screen.getByRole("heading", { name: "Say it, and it’s cut" })).toBeInTheDocument();
    expect(within(screen.getByRole("list", { name: "For example" })).getAllByRole("listitem")).toHaveLength(2);
    expect(screen.getByRole("textbox", { name: "Request" })).toHaveAttribute("placeholder", "Set up the chat to write here");
    fireEvent.click(screen.getByRole("button", { name: "Set up the chat" }));
    expect(useChatSetup.getState().from).toEqual({});
  });

  it("offers to sign in under the answer that was refused", async () => {
    vi.useRealTimers();
    const store = createEditorStore(new FixtureClient());
    await store.getState().openProject("p-walkthrough");
    store.setState({
      connection: { status: "connected", models: [], installed: { claude: true, codex: false } },
      // Another was chosen since: the answer is still Claude's.
      modelId: "codex:default",
      chats: store.getState().chats.map((c) => ({
        ...c,
        messages: [
          { id: "q", role: "user" as const, text: "Cut", at: 1, references: [] },
          { id: "a", role: "agent" as const, text: "", at: 2, references: [], activity: { status: "failed" as const, steps: [], asks: [], edits: 0, error: "This account can't use Claude Code.", refused: { by: "claude" as const, why: "plan" as const } } },
        ],
      })),
    });
    render(
      <StoreContext.Provider value={store}>
        <AgentPanel />
      </StoreContext.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
    expect(useChatSetup.getState().from).toEqual({ provider: "claude", refused: "plan" });
  });
});
