import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { note } from "../../../adapter/host/note";
import { standsStill, usePictureLog, type OnScreen } from "../usePictureLog";

vi.mock("../../../adapter/host/note", () => ({ note: vi.fn() }));
const noted = () => vi.mocked(note).mock.calls.map(([t]) => t);
beforeEach(() => void vi.mocked(note).mockClear());
afterEach(() => void vi.restoreAllMocks());

const log = (what: OnScreen, playing = false, waits = false) =>
  renderHook(({ what, playing, waits, missing }) => usePictureLog(what, playing, waits, missing), { initialProps: { what, playing, waits, missing: null as { message: string; code?: string } | null } });

it("notes each change of what is on screen, once", () => {
  const { rerender } = log("still");
  rerender({ what: "still", playing: true, waits: false, missing: null });
  rerender({ what: "prepared part", playing: true, waits: false, missing: null });
  rerender({ what: "prepared part", playing: true, waits: false, missing: null });
  rerender({ what: "video", playing: true, waits: false, missing: null });
  expect(noted()).toEqual(["picture: still", "picture: still to prepared part, playing", "picture: prepared part to video, playing"]);
});

it("doesn't take the moment two pictures overlap for one that stands still", () => {
  // The next part has its first frame and plays; the one before lies under it a little longer.
  expect(standsStill(true, false, true, true)).toBe(false);
  // It has none yet, or there is no next part.
  expect(standsStill(true, false, true, false)).toBe(true);
  expect(standsStill(true, true, false, false)).toBe(true);
  expect(standsStill(false, true, true, false)).toBe(false);
});

it("notes how long the picture stood still, unless nobody saw it", () => {
  const now = vi.spyOn(performance, "now").mockReturnValue(1000);
  const { rerender } = log("still", true, true);
  now.mockReturnValue(1020);
  rerender({ what: "still", playing: true, waits: false, missing: null });
  rerender({ what: "still", playing: true, waits: true, missing: null });
  now.mockReturnValue(3320);
  rerender({ what: "still", playing: true, waits: false, missing: null });
  expect(noted()).toEqual(["picture: still, playing", "picture stood still for 2300 ms while playing"]);
});

it("notes an error's code, never its words", () => {
  const { rerender } = log("video");
  rerender({ what: "video", playing: false, waits: false, missing: { message: "can't read my holiday.mp4", code: "media_unreadable" } });
  expect(noted()).toEqual(["picture: video", "picture error: media_unreadable"]);
});
