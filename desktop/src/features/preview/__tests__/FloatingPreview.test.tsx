import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Project } from "../../../domain/types";
import { App } from "../../../app/App";
import { mirror } from "../../../live/mirror";
import { cancelFrame, filmSeen, nextFrame } from "../../../app/clock";
import { usePreview } from "../store";

/** A pop-up as the browser gives one: another page of the same origin, which this one draws in. */
function popUp() {
  const el = document.body.appendChild(document.createElement("iframe"));
  const page = el.contentWindow!;
  page.document.documentElement.setAttribute("data-small-window", "");
  const close = vi.fn(() => {
    page.dispatchEvent(new Event("pagehide"));
    el.remove();
  });
  Object.assign(page, { close });
  const open = vi.spyOn(window, "open").mockReturnValue(page);
  return { page, open, close };
}

async function editor() {
  render(<App client={new FixtureClient()} />);
  fireEvent.click(await screen.findByRole("button", { name: "Continue" }));
  return screen.findByRole("button", { name: "Floating preview" });
}

describe("the floating preview", () => {
  beforeEach(() => void vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null));
  afterEach(() => {
    act(() => usePreview.setState({ small: null, opening: false, muted: false }));
    vi.restoreAllMocks();
  });

  it("opens in the film's shape and shows the film: play, another place and sound are the editor's own", async () => {
    const { page, open } = popUp();
    const button = await editor();
    fireEvent.click(button);
    await waitFor(() => expect(button).toHaveAttribute("aria-pressed", "true"));
    expect(open).toHaveBeenCalledWith("/preview.html", "preview", "width=480,height=270");
    const small = within(page.document.body);
    expect(await small.findByRole("main", { name: "First walkthrough, floating preview" })).toBeInTheDocument();
    fireEvent.change(small.getByRole("slider", { name: "Playhead" }), { target: { value: "300" } });
    expect(screen.getAllByRole("slider", { name: "Playhead" })[0]).toHaveAttribute("aria-valuenow", "300");
    fireEvent.click(small.getByRole("button", { name: "Mute preview" }));
    expect(screen.getByRole("button", { name: "Mute preview" })).toHaveAttribute("aria-pressed", "true");
    fireEvent.keyDown(small.getByRole("main"), { key: " " });
    expect(small.getByRole("button", { name: "Pause" })).toBeInTheDocument();
    fireEvent.keyDown(small.getByRole("main"), { key: " " });
    expect(small.getByRole("button", { name: "Play" })).toBeInTheDocument();
  });

  it("only shows the film: no button of it changes anything in it", async () => {
    const { page } = popUp();
    fireEvent.click(await editor());
    const small = within(page.document.body);
    await small.findByRole("main");
    expect(small.getAllByRole("button").map((b) => b.getAttribute("aria-label") ?? b.textContent)).toEqual(["Open editor", "Close the preview", "Play", "Mute preview", "Full screen"]);
  });

  it("goes away with its own button, and with Open editor", async () => {
    const button = await editor();
    for (const name of ["Close the preview", "Open editor"]) {
      const { page, close } = popUp();
      fireEvent.click(button);
      fireEvent.click(await within(page.document.body).findByRole("button", { name }));
      await waitFor(() => expect(close).toHaveBeenCalled());
      await waitFor(() => expect(button).toHaveAttribute("aria-pressed", "false"));
    }
  });

  it("starts a stopped engine again by itself, once, at the same picture", async () => {
    const { page } = popUp();
    const heard = new Set<() => void>();
    const stop = () => heard.forEach((cb) => cb());
    let up = () => {};
    const restartEngine = vi.fn(() => new Promise<void>((r) => (up = r)));
    render(<App client={Object.assign(new FixtureClient(), { onEngineExit: (cb: () => void) => (heard.add(cb), () => heard.delete(cb)), restartEngine })} />);
    fireEvent.click(await screen.findByRole("button", { name: "Continue" }));
    fireEvent.click(await screen.findByRole("button", { name: "Floating preview" }));
    const small = within(page.document.body);
    const slider = await small.findByRole("slider", { name: "Playhead" });
    fireEvent.change(slider, { target: { value: "300" } });
    act(() => stop());
    expect(small.getByText("Lost the film")).toBeInTheDocument();
    expect(small.getByText(/^Tomada is starting again\./)).toBeInTheDocument();
    await act(async () => up());
    await waitFor(() => expect(small.queryByText("Lost the film")).toBeNull());
    expect(small.getByRole("slider", { name: "Playhead" })).toHaveValue("300");
    // Right after it stops again: not for ever.
    act(() => stop());
    expect(small.getByText("Tomada has stopped")).toBeInTheDocument();
    expect(restartEngine).toHaveBeenCalledTimes(1);
  });

  it("stays shut when there can be no window", async () => {
    vi.spyOn(window, "open").mockReturnValue(null);
    const button = await editor();
    fireEvent.click(button);
    await waitFor(() => expect(usePreview.getState().opening).toBe(false));
    expect(button).toHaveAttribute("aria-pressed", "false");
  });

  it("goes on by its own window's frames while the editor is hidden", () => {
    const calls: FrameRequestCallback[] = [];
    const small = { requestAnimationFrame: (c: FrameRequestCallback) => calls.push(c), cancelAnimationFrame: vi.fn() };
    // A hidden page is given none.
    vi.stubGlobal("requestAnimationFrame", vi.fn(() => 7));
    vi.stubGlobal("cancelAnimationFrame", vi.fn());
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    expect(filmSeen()).toBe(false);
    usePreview.setState({ small: { window: small, place: async () => ({ x: 0, y: 0, width: 480, height: 270 }), setPlace: async () => {}, fullScreen() {}, close() {} } as never });
    expect(filmSeen()).toBe(true);
    const tick = vi.fn();
    nextFrame(tick);
    calls[0]!(0);
    expect(tick).toHaveBeenCalledTimes(1);
    // The one asked for in the hidden page is taken back: once it is shown it must not call a second time.
    expect(cancelAnimationFrame).toHaveBeenCalledWith(7);
    cancelFrame(nextFrame(tick));
    expect(small.cancelAnimationFrame).toHaveBeenCalledWith(2);
    // Neither window draws: the film goes on all the same, once.
    vi.useFakeTimers();
    nextFrame(tick);
    vi.advanceTimersByTime(1000);
    expect(tick).toHaveBeenCalledTimes(2);
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("lays the captions over a picture that is without them, and only then", async () => {
    const client = new FixtureClient();
    const film = (client as unknown as { projects: Map<string, Project> }).projects.get("p-walkthrough")!;
    film.sequence.captions = { id: "cc", style: { size: 48, position: "bottom", background: "shadow" }, cues: [{ id: "q", start: 190, end: 230, text: "Said here" }] } as unknown as NonNullable<Project["sequence"]["captions"]>;
    render(<App client={client} />);
    fireEvent.click(await screen.findByRole("button", { name: "Continue" }));
    const { page } = popUp();
    fireEvent.click(await screen.findByRole("button", { name: "Floating preview" }));
    const small = within(page.document.body);
    fireEvent.change(await small.findByRole("slider", { name: "Playhead" }), { target: { value: "200" } });
    expect(screen.getByTestId("viewer-caption")).toHaveTextContent("Said here");
    expect(small.getByTestId("viewer-caption")).toHaveTextContent("Said here");
    // The live picture has them in it.
    act(() => usePreview.setState({ captions: false }));
    expect(small.queryByTestId("viewer-caption")).toBeNull();
  });

  it("takes the live picture only while that is the one on screen", async () => {
    const { page } = popUp();
    fireEvent.click(await editor());
    await within(page.document.body).findByRole("main");
    expect(mirror.take).toBeNull();
    act(() => usePreview.setState({ live: true }));
    expect(mirror.take).not.toBeNull();
    act(() => usePreview.setState({ live: false }));
    expect(mirror.take).toBeNull();
  });
});
