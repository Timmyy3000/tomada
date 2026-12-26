import { act, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Usage } from "../../../adapter/host/host";
import { Monitoring, memory } from "../Monitoring";

const invoke = vi.hoisted(() => vi.fn(async (_command: string, _args?: object): Promise<unknown> => undefined));
vi.mock("@tauri-apps/api/core", async (orig) => ({ ...(await orig<object>()), invoke, isTauri: () => true }));

const GB = 1 << 30;
const playing: Usage = {
  parts: { window: { processor: 4.2, memory: 0.5 * GB, card: 7 }, engine: { processor: 9, memory: 1 * GB, card: 22 } },
  memory: 32 * GB,
  cards: [
    { id: "1", name: "Small", load: 0, memory: 2 << 20, of: null },
    { id: "2", name: "Large", load: 29, memory: 1.5 * GB, of: 8 * GB },
  ],
};
const asked = (command: string) => invoke.mock.calls.filter(([c]) => c === command).length;
const answer = (now: Usage | null | "no") => invoke.mockImplementation(async (c) => (c !== "usage" ? undefined : now === "no" ? Promise.reject("no") : now));
const seconds = (n: number) => act(async () => void (await vi.advanceTimersByTimeAsync(n * 1000)));

beforeEach(() => void vi.useFakeTimers());
afterEach(() => {
  vi.useRealTimers();
  invoke.mockReset();
});

describe("Settings, Monitoring", () => {
  it("says what all of Tomada uses, and which part of it", async () => {
    answer(playing);
    render(<Monitoring />);
    await seconds(0);
    for (const says of ["13%", "1.5 GB", "29%"]) expect(screen.getAllByText(says).length).toBeGreaterThan(0);
    expect(screen.getByText("Graphics card, Large")).toBeInTheDocument();
    // Windows gives every program a little of each card.
    expect(screen.queryByText(/Small/)).toBeNull();
    const row = screen.getByRole("row", { name: /^Engine/ });
    expect(within(row).getAllByRole("cell").map((c) => c.textContent)).toEqual(["9%", "1.0 GB", "22%"]);
    expect(screen.getAllByRole("row")).toHaveLength(3);
    expect(screen.queryByText(/Claude Code/)).toBeNull();
  });

  it("asks once a second while it is there, and not at all after", async () => {
    answer(playing);
    const { unmount } = render(<Monitoring />);
    await seconds(0);
    const [before, done] = [asked("usage"), asked("usage_done")];
    await seconds(3);
    expect(asked("usage")).toBe(before + 3);
    unmount();
    expect(asked("usage_done")).toBe(done + 1);
    await seconds(5);
    expect(asked("usage")).toBe(before + 3);
  });

  it("lets go again when the answer comes after it was closed", async () => {
    let say = (_: Usage) => {};
    invoke.mockImplementation((c) => (c === "usage" ? new Promise((r) => (say = r)) : Promise.resolve(undefined)));
    const { unmount } = render(<Monitoring />);
    unmount();
    const [before, done] = [asked("usage"), asked("usage_done")];
    await act(async () => say(playing));
    expect(asked("usage_done")).toBe(done + 1);
    await seconds(3);
    expect(asked("usage")).toBe(before);
  });

  it("doesn't ask while the window is out of sight", async () => {
    answer(playing);
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    render(<Monitoring />);
    await seconds(3);
    expect(asked("usage")).toBe(0);
    hidden.mockRestore();
    await seconds(1);
    expect(asked("usage")).toBe(1);
  });

  it("says so when Windows doesn't answer, and goes on", async () => {
    answer("no");
    render(<Monitoring />);
    await seconds(0);
    expect(screen.getByText(/^Windows didn’t say/)).toBeInTheDocument();
    answer({ ...playing, cards: [], parts: { ...playing.parts, agent: { processor: 0, memory: 90 << 20, card: 0 } } });
    await seconds(1);
    expect(screen.getByText("Tomada isn’t using the graphics card.")).toBeInTheDocument();
    expect(screen.getByRole("rowheader", { name: "Chat" })).toHaveAttribute("title", expect.stringMatching(/aren’t counted/));
  });

  it("says that its numbers are old when Windows stops answering", async () => {
    answer(playing);
    render(<Monitoring />);
    await seconds(1);
    expect(screen.queryByRole("status")).toBeNull();
    answer("no");
    await seconds(1);
    expect(screen.getByRole("status")).toHaveTextContent(/These numbers are from before/);
    expect(screen.getAllByText("13%").length).toBeGreaterThan(0);
    answer(playing);
    await seconds(1);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("forgets the minute while the window is minimised, and counts from new after", async () => {
    answer(playing);
    render(<Monitoring />);
    await seconds(2);
    const done = asked("usage_done");
    answer(null);
    await seconds(3);
    expect(asked("usage_done")).toBe(done + 1);
    expect(screen.queryByText("13%")).toBeNull();
    answer(playing);
    await seconds(1);
    // One reading: its line begins and ends at the right.
    expect(document.querySelector("path:last-child")!.getAttribute("d")).toMatch(/^M59 [\d.]+$/);
  });

  it("doesn't call it none when Windows doesn't count the graphics card, and tells two of one name apart", async () => {
    answer({ ...playing, cards: null, parts: { engine: { processor: 9, memory: GB, card: null } } });
    render(<Monitoring />);
    await seconds(0);
    expect(screen.getByText(/^Windows doesn’t say what programs use of the graphics card/)).toBeInTheDocument();
    expect(screen.queryByText(/isn’t using/)).toBeNull();
    expect(within(screen.getByRole("row", { name: /^Engine/ })).getAllByRole("cell").at(-1)).toHaveTextContent("–");
    const [one, two] = [40, 60].map((load, i) => ({ id: String(i), name: "Twin", load, memory: GB, of: 8 * GB }));
    answer({ ...playing, cards: [one!, two!] });
    await seconds(1);
    expect(["40%", "60%"].map((s) => screen.getAllByText(s).length)).toEqual([1, 1]);
  });

  it("writes memory in MB until it is a GB", () => {
    expect([memory(90 << 20), memory(GB), memory(39.4 * GB)]).toEqual(["90 MB", "1.0 GB", "39.4 GB"]);
  });
});
