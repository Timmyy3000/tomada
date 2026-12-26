import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { version as own } from "../../../../package.json";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { createEditorStore, StoreContext } from "../../../state/store";
import { SettingsHost } from "../SettingsDialog";
import { Gear } from "../Gear";
import { UpdateButton } from "../UpdateButton";
import { usePreview } from "../../preview/store";
import { inBrief, install, isNewer, later, look, newestOf, restartUpdates, setAuto, update, useUpdates } from "../updates";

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

  it("passes over one that has no file for this computer", () => {
    const files = (...names: string[]) => ({ assets: names.map((name) => ({ name })) });
    expect(newestOf([release("v0.9.0", files("Tomada_0.9.0_aarch64.dmg")), release("v0.8.1", files("SHA256SUMS.txt", "Tomada_0.8.1_x64-setup.exe"))])?.version).toBe("0.8.1");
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
    expect(screen.queryByRole("button", { name: "Update" })).toBeNull();
  });

  it("names the newer one, says what is new, and has the browser download it; the gear shows it, also after a new start", async () => {
    answer(release(`v${NEXT}`));
    const { user, view } = await about();
    expect(document.querySelector('[class*="gear"] [class*="newer"]')).toBeNull();
    await user.click(screen.getByRole("button", { name: "Check for updates" }));
    expect(await screen.findByRole("region", { name: `Tomada ${NEXT}` })).toHaveTextContent("The picture follows as you drag.");
    expect(screen.getByRole("status")).toHaveTextContent(`${NEXT} is out, checked today at`);
    expect(screen.getByRole("img", { name: "A new version is out" })).toBeInTheDocument();
    // This one can't update itself: no page in between, and what to do then.
    await user.click(screen.getByRole("button", { name: "Update" }));
    expect(invoke).toHaveBeenCalledWith("open_download", { version: NEXT });
    expect(invoke).not.toHaveBeenCalledWith("open_release_page", expect.anything());
    expect(screen.getByText(/Your browser downloads the installer\. .*Keep anyway\. After that close Tomada/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "What’s new" }));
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
  /** Longer than saving takes when there is nothing to save. */
  const pause = () => act(() => new Promise((r) => setTimeout(r, 30)));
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

  it("downloads, says how far it is and installs, all at one word of the person's and never before it", async () => {
    const { user, box } = await found();
    expect(invoke).not.toHaveBeenCalledWith("update_download", expect.anything());
    await user.click(await screen.findByRole("button", { name: "Update" }));
    expect(invoke).not.toHaveBeenCalledWith("open_download", expect.anything());
    expect(invoke).toHaveBeenCalledWith("update_download", { version: NEXT, on: expect.anything() });
    act(() => percent(43));
    expect(screen.getByRole("progressbar")).toHaveAttribute("value", "43");
    expect(box).toHaveTextContent("Then Tomada closes, installs it and opens again by itself, or asks you first if you go on working.");
    expect(installs).not.toHaveBeenCalled();
    await act(async () => done());
    await waitFor(() => expect(installs).toHaveBeenCalledOnce());
    expect(box).toHaveTextContent("Closing Tomada to install it");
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

  it.each([["offline", "The download broke off. Nothing was changed.", true], ["missing", "couldn’t get this version by itself", true], ["wrong", "The download isn’t the file we made", false]] as const)("says when it is %s; the browser gets it instead, but never what isn't ours", async (why, says, byBrowser) => {
    const { user } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => fails(why));
    expect(screen.getByRole("alert")).toHaveTextContent(says);
    expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
    expect(installs).not.toHaveBeenCalled();
    if (!byBrowser) return expect(screen.queryByRole("button", { name: "Download the installer" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Download the installer" }));
    expect(invoke).toHaveBeenCalledWith("open_download", { version: NEXT });
    expect(screen.getByText(/Your browser downloads the installer/)).toBeInTheDocument();
  });

  it("waits for an export, an agent and a save, and then asks: the person may be at work again", async () => {
    const { user, store } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    act(() => store.setState({ exporting: true }));
    await act(async () => done());
    expect(screen.getByRole("button", { name: "Restart now" })).toBeDisabled();
    expect(screen.getByText(/Downloaded. It waits until your export is done/)).toBeInTheDocument();
    act(() => store.setState({ exporting: false }));
    expect(installs).not.toHaveBeenCalled();
    // It begins only while the last edits are being saved: not installed after all.
    const settle = async () => (store.setState({ exporting: true }), null);
    await act(() => install({ settle, busy: () => store.getState().busyWith(), unsent: () => null }));
    expect(installs).not.toHaveBeenCalled();
    expect(useUpdates.getState().step).toEqual({ version: NEXT, at: "ready" });
    act(() => store.setState({ exporting: false }));
    await user.click(screen.getByRole("button", { name: "Restart now" }));
    await waitFor(() => expect(installs).toHaveBeenCalledOnce());
  });

  it("saves what is typed before it installs, but not while it has to wait, and stops at what can't be saved", async () => {
    const { user, store } = await found();
    let text: string | null = "12";
    const commit = vi.fn(async () => {});
    store.getState().holdDraft(commit, () => text);
    act(() => store.setState({ exporting: true }));
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => done());
    // Half a number, typed while the export runs, stays in its field.
    expect(commit).not.toHaveBeenCalled();
    act(() => store.setState({ exporting: false }));
    await user.click(screen.getByRole("button", { name: "Restart now" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Not installed yet. “12” can’t be saved as it is.");
    expect(installs).not.toHaveBeenCalled();
    text = null;
    await user.click(screen.getByRole("button", { name: "Restart now" }));
    await waitFor(() => expect(installs).toHaveBeenCalledOnce());
    expect(commit).toHaveBeenCalledBefore(installs);
  });

  it("asks someone who went on working, but not someone who only looks at the update", async () => {
    const { user, store } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await user.click(screen.getByRole("progressbar"));
    await user.keyboard("{Escape}");
    await act(async () => done());
    await waitFor(() => expect(installs).toHaveBeenCalledOnce());
    installs.mockClear();
    act(() => useUpdates.setState({ step: null }));
    act(() => store.getState().openSettings("about"));
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await user.keyboard("a");
    await act(async () => done());
    await pause();
    expect(installs).not.toHaveBeenCalled();
    expect(useUpdates.getState().step).toEqual({ version: NEXT, at: "ready" });
  });

  it("asks when a message in the chat isn't sent: nothing keeps it", async () => {
    const { user, store } = await found();
    await act(() => store.getState().openProject("p-walkthrough"));
    act(() => store.getState().setDraft("Make the title"));
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => done());
    await pause();
    expect(installs).not.toHaveBeenCalled();
    expect(screen.getByText(/You haven’t sent your message in the chat yet/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Restart now" }));
    await waitFor(() => expect(installs).toHaveBeenCalledOnce());
  });

  it("asks when the project's settings were typed and not saved, on another page of the same dialog", async () => {
    const { user, store } = await found();
    await act(() => store.getState().openProject("p-walkthrough"));
    act(() => store.getState().openSettings("project"));
    await user.type(await screen.findByRole("textbox", { name: /name/i }), " two");
    act(() => store.getState().openSettings("about"));
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => done());
    await pause();
    expect(installs).not.toHaveBeenCalled();
    expect(screen.getByText(/What you typed under Project isn’t saved yet/)).toBeInTheDocument();
  });

  it("waits for files being added, and hears of their end though nothing came of it", async () => {
    const { user, store } = await found();
    await act(() => store.getState().openProject("p-walkthrough"));
    let end = () => {};
    vi.spyOn(FixtureClient.prototype, "importFiles").mockImplementation(() => new Promise((_, no) => (end = () => no(new Error("cancelled")))));
    act(() => void store.getState().importFiles([]).catch(() => {}));
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => done());
    expect(screen.getByText(/It waits until your files are added/)).toBeInTheDocument();
    expect(installs).not.toHaveBeenCalled();
    await act(async () => end());
    expect(screen.getByRole("button", { name: "Restart now" })).toBeEnabled();
    vi.restoreAllMocks();
  });

  it("asks someone who watches the film in its small window, or left the editor", async () => {
    const { user } = await found();
    act(() => usePreview.setState({ small: {} as never }));
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => done());
    await pause();
    expect(installs).not.toHaveBeenCalled();
    act(() => {
      usePreview.setState({ small: null });
      useUpdates.setState({ step: null });
    });
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    await user.click(screen.getByRole("button", { name: "Update" }));
    await act(async () => done());
    await pause();
    expect(installs).not.toHaveBeenCalled();
    hidden.mockRestore();
  });

  it("goes back to asking when the last changes take too long to be saved", async () => {
    const { store } = await found();
    vi.useFakeTimers();
    store.getState().holdDraft(() => new Promise(() => {}), () => null);
    act(() => useUpdates.setState({ step: { version: NEXT, at: "ready" } }));
    act(() => screen.getByRole("button", { name: "Restart now" }).click());
    await act(async () => void (await vi.advanceTimersByTimeAsync(10_000)));
    expect(screen.getByRole("alert")).toHaveTextContent("Your last change isn’t saved yet.");
    expect(installs).not.toHaveBeenCalled();
  });

  it("isn't confused by a download that was stopped, when another began", async () => {
    const { user } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    const late = fails;
    await user.click(screen.getByRole("button", { name: "Stop" }));
    await user.click(screen.getByRole("button", { name: "Update" }));
    await act(async () => late("stopped"));
    expect(useUpdates.getState().step?.at).toBe("loading");
  });

  it("goes on with the version it began with, and starts anew with the next one", async () => {
    const { user } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    act(() => useUpdates.setState({ step: { version: NEXT, at: "ready" } }));
    answer(release("v99.2.0"));
    await act(() => look());
    expect(screen.getByRole("region", { name: `Tomada ${NEXT}` })).toHaveTextContent("Downloaded.");
    act(() => useUpdates.setState({ step: { version: NEXT, at: "failed", why: "offline" } }));
    const next = screen.getByRole("region", { name: "Tomada 99.2.0" });
    expect(next).not.toHaveTextContent("broke off");
    expect(screen.getByRole("button", { name: "Update" })).toBeInTheDocument();
  });

  it("tells a full disk from a refusal", async () => {
    installs.mockRejectedValue("full");
    const { user } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => done());
    expect(await screen.findByRole("alert")).toHaveTextContent("There isn’t enough room on the disk");
    expect(screen.queryByRole("button", { name: "Download the installer" })).toBeNull();
  });

  it("says plainly when Windows doesn't start the installer, and keeps the download", async () => {
    installs.mockRejectedValue("refused");
    const { user } = await found();
    await user.click(await screen.findByRole("button", { name: "Update" }));
    await act(async () => done());
    expect(await screen.findByText(/Windows didn’t let Tomada install it/)).toHaveTextContent("Smart App Control");
    expect(screen.getByRole("button", { name: "Download the installer" })).toBeInTheDocument();
    installs.mockResolvedValue(undefined);
    await user.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(installs).toHaveBeenCalledTimes(2));
  });

  it("gets the version before this one as the way back, and says before that what may not open there", async () => {
    const { user } = await found();
    const back = await screen.findByRole("button", { name: "Go back to 0.0.9" });
    expect(screen.queryByText(/may not open/)).toBeNull();
    await user.click(back);
    const asks = screen.getByRole("alertdialog", { name: "Go back to 0.0.9?" });
    expect(asks).toHaveTextContent(`A project you changed in ${own} may not open in 0.0.9.`);
    await user.click(within(asks).getByRole("button", { name: "Cancel" }));
    expect(invoke).not.toHaveBeenCalledWith("open_download", expect.anything());
    // Settings is still there, and the keyboard where it was.
    expect(back).toHaveFocus();
    await user.click(back);
    await user.click(screen.getByRole("button", { name: "Download 0.0.9" }));
    expect(invoke).toHaveBeenCalledWith("open_download", { version: "0.0.9" });
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });
});

describe("the button in the top bar", () => {
  const DAY = 86_400_000;
  const bar = () => {
    const store = createEditorStore(new FixtureClient());
    render(
      <StoreContext.Provider value={store}>
        <UpdateButton />
      </StoreContext.Provider>,
    );
    return userEvent.setup({ delay: null });
  };

  it("isn't there while this is the newest, and gets the newer one at one press", async () => {
    answer(release(`v${own}`));
    await look();
    const user = bar();
    expect(screen.queryByRole("button")).toBeNull();
    let percent = (_: number) => {};
    invoke.mockImplementation(async (command, args) => {
      if (command !== "update_download") return undefined;
      percent = (args as { on: { onmessage: (n: number) => void } }).on.onmessage;
      return new Promise(() => {});
    });
    answer(release(`v${NEXT}`));
    await act(() => look());
    act(() => useUpdates.setState({ possible: true }));
    await user.click(screen.getByRole("button", { name: "Update" }));
    expect(invoke).toHaveBeenCalledWith("update_download", { version: NEXT, on: expect.anything() });
    act(() => percent(43));
    expect(screen.getByRole("button", { name: "Updating 43%" })).toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: `Update to Tomada ${NEXT}` })).toHaveTextContent("Downloading, 43%");
    // The keyboard is on the card, so Stop is one Tab away.
    expect(document.querySelector("[data-update-card]")).toHaveFocus();
    // Closed, it goes on.
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByRole("button", { name: "Updating 43%" })).toBeInTheDocument();
    invoke.mockReset().mockResolvedValue(undefined);
  });

  it("is put off for a week, also over a new start; a newer one still is offered, and the gear's dot stays", async () => {
    answer(release(`v${NEXT}`));
    await look();
    const user = bar();
    await user.click(screen.getByRole("button", { name: /^Not now/ }));
    expect(screen.queryByRole("button")).toBeNull();
    act(restartUpdates);
    expect(screen.queryByRole("button", { name: "Update" })).toBeNull();
    const now = Date.now();
    vi.spyOn(Date, "now").mockReturnValue(now + 7 * DAY + 1);
    act(restartUpdates);
    expect(screen.getByRole("button", { name: "Update" })).toBeInTheDocument();
    // Also after the browser was sent for it, and the card says what to do.
    await user.click(screen.getByRole("button", { name: "Update" }));
    expect(screen.getByRole("dialog")).toHaveTextContent("close Tomada, open the installer");
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: /^Not now/ }));
    expect(screen.queryByRole("button", { name: "Update" })).toBeNull();
    expect(useUpdates.getState().step).toBeNull();
    vi.mocked(Date.now).mockRestore();
    act(() => later(NEXT));
    expect(screen.queryByRole("button", { name: "Update" })).toBeNull();
    // Begun in Settings all the same: how it ends has its place here.
    act(() => useUpdates.setState({ possible: true }));
    invoke.mockRejectedValueOnce("offline");
    await act(() => update(NEXT, { settle: async () => null, busy: () => null, unsent: () => null }));
    expect(screen.getByRole("button", { name: "Not updated" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Not updated");
    answer(release("v99.2.0"));
    await act(() => look());
    expect(screen.getByRole("button", { name: "Update" })).toBeInTheDocument();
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
