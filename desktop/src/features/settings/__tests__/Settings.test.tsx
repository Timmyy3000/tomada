import { closeChatSetup, useChatSetup } from "../../chat-setup/store";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, PALETTE_KEY, PROVIDERS_KEY, StoreContext, THEME_KEY } from "../../../state/store";
import { ThemeSync } from "../../../app/App";
import { SettingsHost, matchesShortcut } from "../SettingsDialog";
import { REFERENCE_TABS, referenceRows, SHORTCUT_GROUPS, spacedKey } from "../../shortcuts/shortcuts";
import { SWATCHES } from "../palettes";
import { livePreviewOn, reloadLivePreview } from "../../../live/setting";

const video = vi.hoisted(() => ({ setting: null as { saved: boolean; now: boolean } | null, set: vi.fn(async () => {}), desktop: false }));
vi.mock("../../../adapter/host/host", async (real) => ({ ...(await real<object>()), isTauri: () => video.desktop, videoSetting: async () => video.setting, setVideoSetting: video.set }));

let store: ReturnType<typeof createEditorStore>;
function mount(client = new FixtureClient()) {
  store = createEditorStore(client);
  render(
    <StoreContext.Provider value={store}>
      <ThemeSync />
      <button type="button">Before</button>
      <SettingsHost />
    </StoreContext.Provider>,
  );
  return userEvent.setup({ delay: null });
}
const dialog = () => screen.getByRole("dialog", { name: "Settings" });
const openWithKeys = () => fireEvent.keyDown(document.body, { key: ",", ctrlKey: true });

beforeEach(() => {
  localStorage.clear();
  video.setting = null;
  video.desktop = false;
  reloadLivePreview();
});
afterEach(() => {
  document.documentElement.removeAttribute("data-theme");
  document.documentElement.removeAttribute("data-palette");
});

describe("Settings (24)", () => {
  it("shows the version the installer carries, under About", async () => {
    const user = mount();
    openWithKeys();
    await user.click(within(dialog()).getByRole("button", { name: "About" }));
    const { version } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8")) as { version: string };
    expect(within(dialog()).getByText(`Tomada Nightly ${version}`)).toBeVisible();
    // What it says it is, is what the installer packs.
    const { bundle } = JSON.parse(readFileSync("src-tauri/tauri.release.conf.json", "utf8")) as { bundle: { icon: string[]; resources: Record<string, string> } };
    expect(bundle.icon).toEqual(["icons/nightly/icon.ico"]);
    expect(bundle.resources["icons/nightly/project.ico"]).toBe("project.ico");
  });

  it("has the live preview on until it is turned off, which is kept", async () => {
    video.desktop = true;
    const user = mount();
    openWithKeys();
    const choice = within(dialog()).getByRole("switch", { name: "Live preview" });
    expect(choice).toHaveAttribute("aria-checked", "true");
    await user.click(choice);
    expect(choice).toHaveAttribute("aria-checked", "false");
    reloadLivePreview();
    expect(livePreviewOn()).toBe(false);
  });

  it("offers video without the graphics card where there is that choice, for the next start", async () => {
    video.setting = { saved: false, now: false };
    const user = mount();
    openWithKeys();
    const choice = await within(dialog()).findByRole("switch", { name: "Play video without the graphics card" });
    expect(choice).toHaveAttribute("aria-checked", "false");
    expect(within(dialog()).queryByRole("status")).toBeNull();
    await user.click(choice);
    expect(video.set).toHaveBeenCalledWith(true);
    expect(await within(dialog()).findByRole("status")).toHaveTextContent("start it again");
    expect(choice).toHaveAttribute("aria-checked", "true");
  });

  it("opens with Ctrl+, on General, and Escape closes it with focus back where it was", () => {
    mount();
    const before = screen.getByRole("button", { name: "Before" });
    before.focus();
    openWithKeys();
    expect(dialog()).toHaveAttribute("aria-modal", "true");
    expect(within(dialog()).getByRole("button", { name: "General" })).toHaveAttribute("aria-current", "page");
    expect(within(dialog()).getByRole("button", { name: "General" })).toHaveFocus();
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(before).toHaveFocus();
  });

  it("doesn't open over another dialog, and keeps the editor's keys from acting behind it", () => {
    mount();
    const other = document.createElement("div");
    other.setAttribute("aria-modal", "true");
    document.body.append(other);
    openWithKeys();
    expect(screen.queryByRole("dialog", { name: "Settings" })).toBeNull();
    other.remove();
    openWithKeys();
    const seen: string[] = [];
    const editor = (e: KeyboardEvent) => seen.push(e.key);
    window.addEventListener("keydown", editor);
    try {
      fireEvent.keyDown(within(dialog()).getByRole("button", { name: "General" }), { key: "s" });
      (document.activeElement as HTMLElement).blur();
      fireEvent.keyDown(document.body, { key: "Delete" });
      expect(seen).toEqual([]);
    } finally {
      window.removeEventListener("keydown", editor);
    }
  });

  it("Appearance and Colour theme apply at once and are kept apart across launches (24A)", async () => {
    const user = mount();
    openWithKeys();
    await user.click(within(dialog()).getByRole("radio", { name: "Light" }));
    expect(document.documentElement).toHaveAttribute("data-theme", "light");
    await user.click(within(dialog()).getByRole("radio", { name: "Dark" }));
    expect(store.getState().theme).toBe("dark");
    expect(document.documentElement).toHaveAttribute("data-theme", "dark");
    await user.click(within(dialog()).getByRole("radio", { name: "Ocean" }));
    expect(document.documentElement).toHaveAttribute("data-palette", "ocean");
    expect(localStorage.getItem(THEME_KEY)).toBe("dark");
    expect(localStorage.getItem(PALETTE_KEY)).toBe("ocean");
    // Swatches show the palette in the appearance now in use.
    const swatch = within(dialog()).getByRole("radio", { name: "Ocean" }).nextElementSibling as HTMLElement;
    expect(swatch.style.background).toBe("rgb(17, 29, 38)"); // ocean's dark ground, #111d26
    await user.click(within(dialog()).getByRole("radio", { name: "Follow system" }));
    expect(localStorage.getItem(PALETTE_KEY)).toBe("ocean");
    const again = createEditorStore(new FixtureClient());
    expect([again.getState().theme, again.getState().palette]).toEqual(["system", "ocean"]);
    await user.click(within(dialog()).getByRole("radio", { name: "Neutral" }));
    expect(document.documentElement).not.toHaveAttribute("data-palette");
  });

  it("under Follow system, swatches follow the OS when it changes appearance", async () => {
    let dark = false;
    const listeners = new Set<() => void>();
    const list = {
      get matches() {
        return dark;
      },
      addEventListener: (_: string, cb: () => void) => listeners.add(cb),
      removeEventListener: (_: string, cb: () => void) => listeners.delete(cb),
    };
    const was = window.matchMedia;
    window.matchMedia = (() => list) as unknown as typeof window.matchMedia;
    try {
      const user = mount();
      openWithKeys();
      await user.click(within(dialog()).getByRole("radio", { name: "Follow system" }));
      const swatch = () => within(dialog()).getByRole("radio", { name: "Ocean" }).nextElementSibling as HTMLElement;
      expect(swatch().style.background).toBe("rgb(234, 242, 246)"); // ocean's light ground, #eaf2f6
      dark = true;
      act(() => listeners.forEach((cb) => cb()));
      expect(swatch().style.background).toBe("rgb(17, 29, 38)"); // ocean's dark ground, #111d26
    } finally {
      window.matchMedia = was;
    }
  });

  it("a new install starts dark and Neutral; what was chosen before stays, Follow system too", () => {
    const now = () => {
      const s = createEditorStore(new FixtureClient()).getState();
      return [s.theme, s.palette];
    };
    localStorage.clear();
    expect(now()).toEqual(["dark", "default"]);
    localStorage.setItem(THEME_KEY, "system");
    localStorage.setItem(PALETTE_KEY, "default"); // 0.2.0's Default
    expect(now()).toEqual(["system", "default"]);
    localStorage.setItem(THEME_KEY, "light");
    localStorage.setItem(PALETTE_KEY, "slate");
    expect(now()).toEqual(["light", "slate"]);
  });

  it("swatches mirror tokens.css and palettes.css", () => {
    for (const [name, modes] of Object.entries(SWATCHES)) {
      const css = readFileSync(`src/styles/${name === "default" ? "tokens" : "palettes"}.css`, "utf8");
      // Slate is what every other palette stands on.
      const of = name === "default" ? "" : name === "slate" ? "[data-palette]" : `[data-palette="${name}"]`;
      const light = css.slice(css.indexOf(name === "default" ? ':root[data-theme="light"] {' : `:root${of} {`));
      const dark = css.slice(css.indexOf(`:root${of}[data-theme="dark"] {`));
      for (const [block, [panel, hover, accent]] of [
        [light, modes.light],
        [dark, modes.dark],
      ] as const) {
        expect(block).toMatch(new RegExp(`--color-panel: ${panel};[\\s\\S]*?--color-hover: ${hover};[\\s\\S]*?--color-accent: ${accent};`));
      }
    }
  });
});

describe("Settings → Keyboard shortcuts (24D–G, 24N–O)", () => {
  async function openShortcuts() {
    const user = mount();
    openWithKeys();
    await user.click(within(dialog()).getByRole("button", { name: "Keyboard shortcuts" }));
    return user;
  }
  const rowOf = (name: string) => within(dialog()).getByRole("rowheader", { name }).closest("tr")!;

  it("shows the registry by category with primary and alternate keys, using UX's labels", async () => {
    const user = await openShortcuts();
    expect(within(dialog()).getByRole("tab", { name: "Editing" })).toHaveAttribute("aria-selected", "true");
    expect(rowOf("Split every track")).toHaveTextContent("Ctrl + Shift + KCtrl + Shift + B");
    expect(rowOf("Delete selection")).toHaveTextContent("DeleteBackspace");
    await user.click(within(dialog()).getByRole("tab", { name: "Timeline" }));
    expect(rowOf("Toggle snapping")).toHaveTextContent("S");
    expect(rowOf("Fit timeline")).toHaveTextContent("\\Shift + Z");
    await user.click(within(dialog()).getByRole("tab", { name: "Tools" }));
    expect(within(dialog()).getAllByRole("rowheader").map((r) => r.textContent)).toEqual([
      "Selection tool",
      "Razor tool",
      "Insert selected media at playhead",
      "New project",
      "Open project",
      "Open settings",
      "Keyboard shortcuts",
    ]);
    expect(rowOf("Open settings")).toHaveTextContent("Ctrl + ,");
  });

  it("moves between categories with the arrow keys", async () => {
    await openShortcuts();
    const editing = within(dialog()).getByRole("tab", { name: "Editing" });
    act(() => editing.focus());
    fireEvent.keyDown(editing, { key: "ArrowRight" });
    expect(within(dialog()).getByRole("tab", { name: "Timeline" })).toHaveFocus();
    expect(within(dialog()).getByRole("tab", { name: "Timeline" })).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(document.activeElement!, { key: "End" });
    expect(within(dialog()).getByRole("tab", { name: "Tools" })).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    expect(within(dialog()).getByRole("tab", { name: "Editing" })).toHaveFocus();
  });

  it("searches every category by name and binding; Escape clears before it closes; no match offers Clear search", async () => {
    const user = await openShortcuts();
    const search = within(dialog()).getByRole("searchbox", { name: "Search shortcuts" });
    await user.type(search, "play");
    expect(within(dialog()).queryByRole("tablist")).toBeNull();
    expect(within(dialog()).getAllByRole("heading", { level: 3 }).map((h) => h.textContent)).toEqual(["Editing", "Playback", "Tools"]);
    expect(within(dialog()).getByRole("rowheader", { name: "Split at playhead" })).toBeInTheDocument();
    expect(within(dialog()).getByRole("rowheader", { name: "Play or pause" })).toBeInTheDocument();
    await user.clear(search);
    await user.type(search, "ctrl + shift + k");
    expect(within(dialog()).getAllByRole("rowheader").map((r) => r.textContent)).toEqual(["Split every track"]);
    fireEvent.keyDown(search, { key: "Escape" });
    expect(search).toHaveValue("");
    expect(dialog()).toBeInTheDocument();
    await user.type(search, "playx");
    expect(within(dialog()).getByText("No shortcuts match “playx”")).toBeInTheDocument();
    // The link under the message (the field's × has the same name).
    await user.click(within(dialog()).getAllByRole("button", { name: "Clear search" }).at(-1)!);
    expect(search).toHaveValue("");
    expect(search).toHaveFocus();
    expect(within(dialog()).getByRole("tablist")).toBeInTheDocument();
  });

  it("keeps Tab inside the dialog", async () => {
    const user = await openShortcuts();
    for (let i = 0; i < 12; i++) {
      await user.tab();
      expect(dialog().contains(document.activeElement)).toBe(true);
    }
  });

  it("every category has rows, and every row is a registry entry", () => {
    for (const t of REFERENCE_TABS) expect(referenceRows(t).length).toBeGreaterThan(0);
    const all = SHORTCUT_GROUPS.flatMap((g) => g.items);
    for (const t of REFERENCE_TABS) for (const r of referenceRows(t)) expect(all).toContain(r);
    expect(matchesShortcut({ action: "Undo", keys: ["Ctrl+Z"] }, "ctrl+z")).toBe(true);
    expect(spacedKey("Ctrl+=")).toBe("Ctrl + =");
    expect(spacedKey("Alt+Shift+← / →")).toBe("Alt + Shift + ← / →");
  });
});

describe("Settings > Project", () => {
  const openProject = async () => {
    const user = mount();
    await act(async () => {
      await store.getState().openProject("p-walkthrough");
      store.getState().openSettings("project");
    });
    return user;
  };

  it("starts anew when another film took the project's place", async () => {
    const user = await openProject();
    const client = store.getState().client;
    let films = 0;
    Object.assign(client, { filmsAt: () => films, changedElsewhere: async () => films > 0 });
    const name = () => within(dialog()).getByLabelText<HTMLInputElement>(/^(Project )?[Nn]ame/);
    const was = name().value;
    await user.type(name(), " typed for the last one");
    films = 1;
    await act(() => store.getState().syncExternal());
    expect(name()).toHaveValue(was);
    expect(store.getState().toast?.text).toBe("What you typed in Settings wasn’t saved: this is another film now.");
  });

  it("is there only with a project open", () => {
    mount();
    openWithKeys();
    expect(within(dialog()).queryByRole("button", { name: "Project" })).toBeNull();
  });

  it("saves what was changed and closes; Save changes waits for a change", async () => {
    const user = await openProject();
    expect(within(dialog()).getByRole("button", { name: "Project" })).toHaveAttribute("aria-current", "page");
    const save = within(dialog()).getByRole("button", { name: "Save changes" });
    expect(save).toBeDisabled();
    await user.clear(within(dialog()).getByLabelText("Name"));
    await user.type(within(dialog()).getByLabelText("Name"), "Renamed cut");
    await user.click(save);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(store.getState().project?.name).toBe("Renamed cut");
  });

  it("starts over for another project, and never saves one's name into the other", async () => {
    const user = await openProject();
    await user.type(within(dialog()).getByLabelText("Name"), " two");
    await act(async () => void (await store.getState().openProject("p-launch")));
    expect(within(dialog()).getByLabelText("Name")).toHaveValue("Launch teaser");
    expect(within(dialog()).getByRole("button", { name: "Save changes" })).toBeDisabled();
    expect(store.getState().project?.name).toBe("Launch teaser");
  });

  it("refuses a save whose turn comes after another project has opened", async () => {
    mount();
    await act(async () => void (await store.getState().openProject("p-walkthrough")));
    const next = store.getState().project!;
    const save = store.getState().saveSettings({ title: "Typed for the first" });
    store.setState({ project: { ...next, id: "p-other", name: "Other" } });
    await expect(save).rejects.toThrow("Another project is open now. Nothing was saved.");
    expect(store.getState().project?.name).toBe("Other");
  });

  it("asks before closing drops what was typed, also from another page", async () => {
    const user = await openProject();
    await user.type(within(dialog()).getByLabelText("Name"), " two");
    await user.click(within(dialog()).getByRole("button", { name: "General" }));
    await user.click(within(dialog()).getByRole("button", { name: "Close" }));
    const question = screen.getByRole("alertdialog", { name: "Discard changes?" });
    await user.click(within(question).getByRole("button", { name: "Keep editing" }));
    await user.click(within(dialog()).getByRole("button", { name: "Project" }));
    expect(within(dialog()).getByLabelText("Name")).toHaveValue("First walkthrough two");
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Discard" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(store.getState().project?.name).toBe("First walkthrough");
  });
});

describe("Settings > Providers (24B, C, M)", () => {
  const openProviders = (installed: { claude: boolean; codex: boolean }) => {
    const user = mount();
    act(() => {
      store.setState({ connection: { status: "disconnected", models: [], installed } });
      store.getState().openSettings();
    });
    return user;
  };
  const row = (name: string) => screen.getByText(name, { selector: "span" }).closest("li")!;

  it("is the Chat page, names Claude Code, and offers no Connect for a provider that isn't installed (24M)", async () => {
    const user = openProviders({ claude: true, codex: false });
    await user.click(within(dialog()).getByRole("button", { name: "Chat" }));
    expect(within(dialog()).getByRole("heading", { name: "Chat" })).toBeInTheDocument();
    expect(within(row("Codex")).getByText("Not installed")).toBeInTheDocument();
    expect(within(row("Codex")).queryByRole("button")).toBeNull();
    expect(within(row("Claude Code")).getByText("Not connected")).toBeInTheDocument();
    expect(within(row("Claude Code")).getByRole("button", { name: "Connect Claude Code" })).toHaveTextContent("Connect");
    expect(dialog().textContent).not.toMatch(/API key/i);
  });

  it("connects and disconnects for Tomada only, and keeps the choice (24B)", async () => {
    const user = openProviders({ claude: true, codex: true });
    await user.click(within(dialog()).getByRole("button", { name: "Chat" }));
    await user.click(screen.getByRole("button", { name: "Connect Codex" }));
    expect(within(row("Codex")).getByText("Connected")).toBeInTheDocument();
    const disconnect = screen.getByRole("button", { name: "Disconnect Codex" });
    expect(disconnect).toHaveAccessibleDescription("Tomada only");
    expect(JSON.parse(localStorage.getItem(PROVIDERS_KEY)!)).toEqual({ claude: false, codex: true });
    await user.click(disconnect);
    expect(within(row("Codex")).getByText("Not connected")).toBeInTheDocument();
    expect(JSON.parse(localStorage.getItem(PROVIDERS_KEY)!)).toEqual({ claude: false, codex: false });
  });

  it("has the way to the chat's setup at the top, always, and says what it is good for", async () => {
    const user = openProviders({ claude: true, codex: true });
    act(() => store.getState().openSettings("providers"));
    const setUp = () => screen.getByRole("region", { name: "Setup" });
    const is = (claude: boolean, codex: boolean, signedOut: boolean) => act(() => store.setState({ agentProviders: { claude: { connected: claude, signedOut }, codex: { connected: codex, signedOut: false } } }));
    for (const [claude, codex, signedOut, says] of [
      [false, false, false, /^Say what to change/],
      [true, false, false, "Add Codex, or sign in with another account."],
      [false, true, false, "Add Claude Code, or sign in with another account."],
      [true, true, false, "Sign in again, or with another account."],
      [true, false, true, /^Say what to change/],
    ] as const) {
      is(claude, codex, signedOut);
      expect(setUp()).toHaveTextContent(says);
      // Before what it leads to, and once.
      expect(setUp().compareDocumentPosition(row("Claude Code")) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
      expect(within(dialog()).getAllByRole("button", { name: /^Set up/ })).toHaveLength(1);
    }
    // One that isn't there has no button of its own for the same.
    act(() => store.setState({ programs: { codex: { installed: false, signedIn: null } } }));
    expect(within(row("Codex")).getByText("Not installed")).toBeInTheDocument();
    expect(within(dialog()).getAllByRole("button", { name: /^Set up/ })).toHaveLength(1);
    await user.click(screen.getByRole("button", { name: "Set up the chat" }));
    expect(useChatSetup.getState().from).toEqual({});
    act(closeChatSetup);
  });

  it("leads to the setup's sign-in for one that isn't signed in", async () => {
    const user = openProviders({ claude: true, codex: true });
    act(() => store.setState({ agentProviders: { claude: { connected: true, signedOut: true }, codex: { connected: true, signedOut: true } } }));
    await user.click(within(dialog()).getByRole("button", { name: "Chat" }));
    for (const name of ["Codex", "Claude Code"]) {
      expect(within(row(name)).getByText("Not signed in")).toBeInTheDocument();
      expect(within(row(name)).getAllByRole("button").map((b) => b.getAttribute("aria-label"))).toEqual([`Sign in to ${name}`, `Disconnect ${name}`]);
    }
    await user.click(screen.getByRole("button", { name: "Sign in to Codex" }));
    expect(useChatSetup.getState().from).toEqual({ provider: "codex" });
    closeChatSetup();
    act(() => store.setState({ agentProviders: { claude: { connected: true, signedOut: false }, codex: { connected: true, signedOut: true } } }));
    expect(within(row("Claude Code")).getByRole("button", { name: "Disconnect Claude Code" })).toBeInTheDocument();
  });

  it("knows without a project what is installed and signed in, and hears it when the person comes back", async () => {
    const programs = { claude: { installed: false, signedIn: null as boolean | null }, codex: { installed: true, signedIn: false as boolean | null } };
    const user = mount(Object.assign(new FixtureClient(), { chatProgram: async (p: "claude" | "codex") => ({ ...programs[p] }) }));
    act(() => store.getState().openSettings("providers"));
    expect(await within(row("Claude Code")).findByText("Not installed")).toBeInTheDocument();
    // Connected isn't signed in: said before the first request.
    await user.click(screen.getByRole("button", { name: "Connect Codex" }));
    expect(await screen.findByRole("button", { name: "Sign in to Codex" })).toBeInTheDocument();
    expect(within(row("Codex")).queryByText("Connected")).toBeNull();
    programs.codex.signedIn = true;
    programs.claude.installed = true;
    act(() => void window.dispatchEvent(new Event("focus")));
    expect(await within(row("Codex")).findByText("Connected")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Connect Claude Code" })).toBeInTheDocument();
  });
});
