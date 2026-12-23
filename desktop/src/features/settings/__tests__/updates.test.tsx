import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { version as own } from "../../../../package.json";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { SettingsHost } from "../SettingsDialog";
import { Gear } from "../Gear";
import { inBrief, install, isNewer, look, newestOf, restartUpdates, setAuto, useUpdates } from "../updates";

const invoke = vi.hoisted(() => vi.fn(async (_command: string, _args?: object): Promise<unknown> => undefined));
vi.mock("@tauri-apps/api/core", async (orig) => ({ ...(await orig<object>()), invoke, isTauri: () => true, Channel: class { onmessage = () => {}; } }));

const NEXT = "99.1.0";
/** As GitHub lists them: every one a pre-release. */
const release = (tag: string, more: object = {}) => ({ tag_name: tag, draft: false, prerelease: true, body: "The picture follows as you drag.\n\n## What's new\n\nMore.", ...more });
const github = vi.fn();
const answer = (...releases: object[]) => github.mockResolvedValue({ ok: true, status: 200, json: async () => releases });

beforeEach(() => {
  vi.stubGlobal("fetch", github);
  restartUpdates();
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

describe("which release is newer", () => {
  it("goes by the numbers, not the letters or the date", () => {
    expect([isNewer("0.10.0", "0.9.9"), isNewer("1.0.0", "0.99.99"), isNewer("0.4.1", "0.4.1"), isNewer("0.4.0", "0.4.1"), isNewer("nightly", "0.4.1")]).toEqual([true, true, false, false, false]);
    expect(newestOf([release("v0.4.2"), release("v0.10.0"), release("v0.9.0")])?.version).toBe("0.10.0");
  });

  it("passes over drafts and what isn't a version of the app, and refuses what isn't a list", () => {
    expect(newestOf([release("v9.0.0", { draft: true }), release("engine-9.0.0"), release("v9.0.0-rc.1"), { tag_name: 5 }, {}, release("v0.4.2")])?.version).toBe("0.4.2");
    expect(newestOf([])).toBeNull();
    expect(() => newestOf({ message: "API rate limit exceeded" })).toThrow();
  });

  it("says what is new in a line or two, without the marks of its notes", () => {
    expect(inBrief("# Tomada\n\nChange a **number** by hand. See [the docs](https://x.y).\n\n## More")).toBe("Change a number by hand. See the docs.");
    const long = inBrief(`${"You can now do this thing. ".repeat(20)}`);
    expect(long.length).toBeLessThanOrEqual(220);
    expect(long).toMatch(/thing\.$/);
    expect(inBrief("word ".repeat(100))).toMatch(/word…$/);
    expect(inBrief("")).toBe("");
  });
});

async function about() {
  const store = createEditorStore(new FixtureClient());
  store.getState().openSettings("about");
  const view = render(
    <StoreContext.Provider value={store}>
      <SettingsHost />
      <Gear>gear</Gear>
    </StoreContext.Provider>,
  );
  return { user: userEvent.setup({ delay: null }), view, store };
}

describe("Settings > About", () => {
  it("checks when asked, sends nothing of the person's, and says it is up to date", async () => {
    answer(release(`v${own}`));
    const { user } = await about();
    expect(screen.getByRole("status")).toHaveTextContent("Not checked for a new version yet");
    await user.click(screen.getByRole("button", { name: "Check for updates" }));
    await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent(/^Up to date, checked today at /));
    const [url, options] = github.mock.calls[0]! as [string, RequestInit];
    expect(url).toMatch(/^https:\/\/api\.github\.com\/repos\/[^?]+\/releases\?per_page=20$/);
    expect(options).toMatchObject({ credentials: "omit", referrerPolicy: "no-referrer", headers: { accept: "application/vnd.github+json" } });
    expect(options.body).toBeUndefined();
    expect(screen.queryByRole("button", { name: "Open download page" })).toBeNull();
  });

  it("names the newer one, says what is new, and opens its page; the gear shows it, also after a new start", async () => {
    answer(release(`v${NEXT}`));
    const { user, view } = await about();
    expect(document.querySelector('[class*="gear"] [class*="newer"]')).toBeNull();
    await user.click(screen.getByRole("button", { name: "Check for updates" }));
    expect(await screen.findByRole("region", { name: `Tomada ${NEXT}` })).toHaveTextContent("The picture follows as you drag.");
    expect(screen.getByRole("status")).toHaveTextContent(`${NEXT} is out, checked today at`);
    expect(screen.getByRole("img", { name: "A new version is out" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Open download page" }));
    expect(invoke).toHaveBeenCalledWith("open_release_page", { version: NEXT });
    view.unmount();
    act(restartUpdates);
    await about();
    expect(document.querySelector('[class*="gear"] [class*="newer"]')).not.toBeNull();
  });

  it("says so calmly when there is no answer, and keeps what it knew", async () => {
    answer(release(`v${NEXT}`));
    await look();
    github.mockRejectedValue(new TypeError("Failed to fetch"));
    const { user } = await about();
    await user.click(screen.getByRole("button", { name: "Check for updates" }));
    await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("GitHub didn’t answer. Try again when you’re online."));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByRole("region", { name: `Tomada ${NEXT}` })).toBeInTheDocument();
  });
});

describe("updating from inside the app", () => {
  /** What the native side answers, by command; a download waits until `done` or `fails`. */
  let done: () => void, fails: (why: string) => void, percent: (n: number) => void;
  const installs = vi.fn(async (): Promise<unknown> => undefined);
  beforeEach(() => {
    installs.mockReset().mockResolvedValue(undefined);
    invoke.mockImplementation(async (command, args) => {
      if (command === "update_possible") return true;
      if (command === "update_install") return installs();
      if (command !== "update_download") return undefined;
      percent = (args as { on: { onmessage: (n: number) => void } }).on.onmessage;
      return new Promise<void>((yes, no) => ((done = yes), (fails = no)));
    });
  });
  afterEach(() => void invoke.mockReset().mockResolvedValue(undefined));
  const found = async () => {
    answer(release(`v${NEXT}`), release(`v${own}`), release("v0.0.9"));
    const at = await about();
    await at.user.click(screen.getByRole("button", { name: "Check for updates" }));
    return { ...at, box: await screen.findByRole("region", { name: `Tomada ${NEXT}` }) };
  };

  it("downloads only at the person's word, says how far it is, and installs only at another", async () => {
    const { user, box } = await found();
    expect(invoke).not.toHaveBeenCalledWith("update_download", expect.anything());
    expect(screen.queryByRole("button", { name: "Open download page" })).toBeNull();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    expect(invoke).toHaveBeenCalledWith("update_download", { version: NEXT, on: expect.anything() });
    act(() => percent(43));
    expect(screen.getByRole("progressbar")).toHaveAttribute("value", "43");
    await act(async () => done());
    expect(box).toHaveTextContent("Ready to install. Tomada closes, installs it and opens again.");
    expect(installs).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Install and restart" }));
    expect(installs).toHaveBeenCalledOnce();
  });

  it("stops, and what comes in later changes nothing", async () => {
    const { user } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await user.click(screen.getByRole("button", { name: "Stop" }));
    expect(invoke).toHaveBeenCalledWith("update_stop");
    act(() => percent(80));
    await act(async () => fails("stopped"));
    expect(screen.getByRole("button", { name: "Update" })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it.each([["offline", "The download broke off. Nothing was changed."], ["wrong", "The download isn’t the file we made"], ["missing", "This version can’t be installed from here."]])("says when it is %s, and leaves the download page", async (why, says) => {
    const { user } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => fails(why));
    expect(screen.getByRole("alert")).toHaveTextContent(says);
    expect(screen.getByRole("button", { name: "Open download page" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
  });

  it("waits for an export, an agent and a save, and saves what is typed first", async () => {
    const { user, store } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => done());
    act(() => store.setState({ exporting: true }));
    expect(screen.getByRole("button", { name: "Install and restart" })).toBeDisabled();
    expect(screen.getByText(/It waits until your export is done/)).toBeInTheDocument();
    act(() => store.setState({ exporting: false, saveState: { kind: "failed", message: "x" } }));
    expect(screen.getByText(/isn’t saved yet/)).toBeInTheDocument();
    act(() => store.setState({ saveState: { kind: "saved", at: 1 } }));
    // It begins only while the last edits are being saved: not installed after all.
    await act(() => install(async () => store.setState({ exporting: true }), () => store.getState().busyWith()));
    expect(installs).not.toHaveBeenCalled();
    expect(useUpdates.getState().step).toEqual({ version: NEXT, at: "ready" });
  });

  it("says plainly when Windows doesn't start the installer, and keeps the download", async () => {
    installs.mockRejectedValue("refused");
    const { user } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => done());
    await user.click(screen.getByRole("button", { name: "Install and restart" }));
    expect(await screen.findByText(/Windows didn’t let Tomada install it/)).toHaveTextContent("Smart App Control");
    expect(screen.getByRole("button", { name: "Open download page" })).toBeInTheDocument();
    installs.mockResolvedValue(undefined);
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(installs).toHaveBeenCalledTimes(2);
  });

  it("links the version before this one as the way back", async () => {
    const { user } = await found();
    await user.click(await screen.findByRole("button", { name: "Get 0.0.9" }));
    expect(invoke).toHaveBeenCalledWith("open_release_page", { version: "0.0.9" });
  });
});

describe("the quiet look", () => {
  const HOUR = 3_600_000;
  const pass = (ms: number) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));
  beforeEach(() => void vi.useFakeTimers());

  it("is once a day, and not again after a new start on the same day", async () => {
    answer(release(`v${own}`));
    const { view } = await about();
    expect(github).not.toHaveBeenCalled();
    await pass(HOUR);
    expect(github).toHaveBeenCalledTimes(1);
    await pass(22 * HOUR);
    expect(github).toHaveBeenCalledTimes(1);
    view.unmount();
    act(restartUpdates);
    await about();
    await pass(60_000);
    expect(github).toHaveBeenCalledTimes(1);
    await pass(3 * HOUR);
    expect(github).toHaveBeenCalledTimes(2);
  });

  it("says nothing when there is no answer, and isn't tried at all without a connection", async () => {
    github.mockRejectedValue(new TypeError("Failed to fetch"));
    await about();
    await pass(HOUR);
    expect(github).toHaveBeenCalledTimes(1);
    expect(useUpdates.getState().failed).toBe(false);
    expect(screen.getByRole("status")).toHaveTextContent("Not checked for a new version yet");
    vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
    await pass(48 * HOUR);
    expect(github).toHaveBeenCalledTimes(1);
  });

  it("stops with the switch, which is remembered", async () => {
    await about();
    act(() => setAuto(false));
    expect(screen.getByRole("switch", { name: "Look for a new version once a day" })).not.toBeChecked();
    act(restartUpdates);
    await pass(48 * HOUR);
    expect(github).not.toHaveBeenCalled();
    expect(useUpdates.getState().auto).toBe(false);
  });
});
