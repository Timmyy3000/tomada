import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { FixtureClient } from "../../../adapter/fixtureClient";
import { isAudible } from "../../../domain/edits";
import { createEditorStore, StoreContext } from "../../../state/store";
import { Timeline } from "../Timeline";
import { cancelPointer, moveTo, pressItem } from "../../../test/itemDrag";
import { planInsert } from "../editMath";
import type { EditOp } from "../../../domain/edits";
import { defaultRole, isAudioTrack, rangeReadout, rulerPickRange } from "../trackStyle";

const { readFileSync } = (await import("node:fs")) as { readFileSync(path: string, encoding: "utf8"): string };
const timelineCss = readFileSync("src/features/timeline/TrackMenu.module.css", "utf8");
const rule = (selector: string) => {
  const at = timelineCss.indexOf(`${selector} {`);
  expect(at).toBeGreaterThanOrEqual(0);
  return timelineCss.slice(at, timelineCss.indexOf("}", at));
};

async function setup() {
  const store = createEditorStore(new FixtureClient());
  await store.getState().openProject("p-walkthrough");
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
  return store;
}

const clip = (name: RegExp) => screen.getAllByRole("button", { name }).find((el) => el.hasAttribute("data-clip-id"))!;
const trackOf = (store: Awaited<ReturnType<typeof setup>>, id: string) => store.getState().project!.sequence.tracks.find((t) => t.id === id)!;

/** The roles, beside the open menu. */
const roles = () => {
  fireEvent.click(screen.getByRole("menuitem", { name: /^Role/ }));
  return screen.getByRole("menu", { name: "Role" });
};

describe("Track role and colour menu", () => {
  it("opens from the role icon, tints clips with the chosen colour, and Undo restores", async () => {
    const store = await setup();
    const icon = screen.getByRole("button", { name: "Track V1 role and colour" });
    expect(icon).toHaveAttribute("aria-haspopup", "menu");
    expect(icon).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(icon);
    expect(icon).toHaveAttribute("aria-expanded", "true");
    const menu = screen.getByRole("menu", { name: "Track V1 role and colour" });
    expect(within(menu).getByRole("menuitem", { name: "Lock" })).toHaveFocus();
    // Its roles open beside it, on the one it has; video tracks get the five picture roles.
    const list = roles();
    const video = within(list).getByRole("menuitemradio", { name: "Video" });
    expect(video).toHaveAttribute("aria-checked", "true");
    expect(video).toHaveFocus();
    expect(within(list).getAllByRole("menuitemradio").map((el) => el.textContent)).toEqual(["Video", "B-roll", "Inset", "Image", "Title"]);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu", { name: "Role" })).toBeNull();
    expect(within(menu).getByRole("menuitem", { name: /^Role/ })).toHaveFocus();
    // Automatic colour for Video is blue.
    expect(clip(/^interview-b\.mp4, V1/)).toHaveAttribute("data-color", "blue");
    expect(within(menu).getByRole("menuitemradio", { name: "Blue clip colour" })).toHaveAttribute("aria-checked", "true");

    await act(async () => fireEvent.click(within(menu).getByRole("menuitemradio", { name: "Teal clip colour" })));
    expect(trackOf(store, "t-v1").color).toBe("teal");
    expect(clip(/^interview-b\.mp4, V1/)).toHaveAttribute("data-color", "teal");
    expect(clip(/^interview-b\.mp4, V1/).style.getPropertyValue("--clip-tint")).toBe("var(--track-teal)");
    expect(store.getState().toast?.text).toBe("Set V1 colour to teal");
    // Picking a colour closes the menu, back on the role icon.
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(icon).toHaveFocus();
    // Other tracks keep their own tint.
    expect(clip(/^interview-b\.mp4, A1/)).toHaveAttribute("data-color", "green");

    await act(async () => store.getState().undo());
    expect(trackOf(store, "t-v1").color).toBeNull();
    expect(clip(/^interview-b\.mp4, V1/)).toHaveAttribute("data-color", "blue");
  });

  it("changing the role updates the icon and automatic tint; Reset to automatic restores", async () => {
    const store = await setup();
    fireEvent.click(screen.getByRole("button", { name: "Track V1 role and colour" }));
    const menu = screen.getByRole("menu");
    const list = roles();
    await act(async () => fireEvent.click(within(list).getByRole("menuitemradio", { name: "Title" })));
    expect(trackOf(store, "t-v1").role).toBe("title");
    expect(store.getState().toast?.text).toBe("Set V1 role to Title");
    expect(clip(/^interview-b\.mp4, V1/)).toHaveAttribute("data-color", "violet");
    await act(async () => fireEvent.click(within(menu).getByRole("menuitemradio", { name: "Rose clip colour" })));
    expect(trackOf(store, "t-v1").color).toBe("rose");

    // The colour closed the menu; open it again to reset.
    fireEvent.click(screen.getByRole("button", { name: "Track V1 role and colour" }));
    await act(async () => fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Reset to automatic" })));
    expect(trackOf(store, "t-v1").role).toBe("video");
    expect(trackOf(store, "t-v1").color).toBeNull();
    expect(clip(/^interview-b\.mp4, V1/)).toHaveAttribute("data-color", "blue");
    expect(store.getState().toast?.text).toBe("Reset V1 to automatic");
  });

  it("audio tracks offer the audio roles", async () => {
    await setup();
    fireEvent.click(screen.getByRole("button", { name: "Track A1 role and colour" }));
    const list = roles();
    expect(within(list).getAllByRole("menuitemradio").map((el) => el.textContent)).toEqual(["Audio", "Dialogue", "Voiceover", "Music", "Effects"]);
    // UX: Effects has its own icon (Zap); generic Audio keeps AudioLines.
    const icon = (name: string) => within(list).getByRole("menuitemradio", { name }).querySelector("svg")!.getAttribute("class");
    expect(icon("Effects")).toContain("lucide-zap");
    expect(icon("Audio")).toContain("lucide-audio-lines");
  });

  it("a role change never changes a track's kind: A1 as Music stays an audio track", async () => {
    const store = await setup();
    fireEvent.click(screen.getByRole("button", { name: "Track A1 role and colour" }));
    const list = roles();
    await act(async () => fireEvent.click(within(list).getByRole("menuitemradio", { name: "Music" })));
    const a1 = trackOf(store, "t-a1");
    expect(a1.role).toBe("music");
    expect(isAudioTrack(a1)).toBe(true);
    // The menu still lists audio roles and Solo, height stays 42, the head keeps its speaker.
    fireEvent.click(screen.getByRole("button", { name: "Track A1 role and colour" }));
    fireEvent.click(screen.getByRole("button", { name: "Track A1 role and colour" }));
    expect(screen.getByRole("menuitem", { name: "Solo" })).toBeInTheDocument();
    expect(within(roles()).getByRole("menuitemradio", { name: "Music" })).toHaveAttribute("aria-checked", "true");
    expect(within(screen.getByRole("menu", { name: "Role" })).queryByRole("menuitemradio", { name: "Video" })).toBeNull();
    const row = document.querySelector<HTMLElement>('[data-track-id="t-a1"]')!;
    expect(row.style.height).toBe("42px");
    expect(screen.getByRole("button", { name: "Mute A1" })).toBeInTheDocument();
    expect(clip(/^interview-b\.mp4, A1/)).toHaveAttribute("data-audio");
    // Audio drops still land on it, and picture drops don't.
    const { sequence: seq, media } = store.getState().project!;
    const music = media.find((m) => m.id === "m-music")!;
    const product = media.find((m) => m.id === "m-product")!;
    const sound = planInsert(seq, music, 900, 60);
    expect(sound.ok && sound.rows.sound).toBe("t-a1");
    expect(planInsert(seq, product, 900, 60, "t-a1").ok).toBe(false);
    act(() => store.getState().selectAsset("m-music"));
    pressItem({ kind: "asset", assetId: "m-music", label: "music" });
    moveTo(row, 900);
    expect(row).not.toHaveAttribute("data-reject");
    expect(row.querySelector('[class*="slot"]')).not.toBeNull();
    cancelPointer();
  });

  it("arrow keys move through the menu, its roles and its colours, Enter on a colour applies and closes, Esc closes and returns focus", async () => {
    const user = userEvent.setup();
    const store = await setup();
    const icon = screen.getByRole("button", { name: "Track V2 role and colour" });
    await user.click(icon);
    expect(screen.getByRole("menuitem", { name: "Lock" })).toHaveFocus();
    await user.keyboard("{ArrowDown}{ArrowRight}");
    expect(screen.getByRole("menuitemradio", { name: "Inset" })).toHaveFocus();
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("menuitemradio", { name: "Image" })).toHaveFocus();
    await user.keyboard("{ArrowLeft}");
    expect(screen.getByRole("menuitem", { name: /^Role/ })).toHaveFocus();
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("menuitemradio", { name: "Teal clip colour" })).toHaveFocus();
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("menuitemradio", { name: "Blue clip colour" })).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(trackOf(store, "t-v2").color).toBe("blue");
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(icon).toHaveFocus();
    await user.click(icon);
    await user.keyboard("{End}");
    expect(screen.getByRole("menuitem", { name: /^Delete track/ })).toHaveFocus();
    await user.keyboard("{ArrowUp}");
    expect(screen.getByRole("menuitem", { name: "Show keyframes" })).toHaveFocus();
    await user.keyboard("{ArrowDown}{ArrowDown}");
    expect(screen.getByRole("menuitem", { name: "Lock" })).toHaveFocus();

    const selectedBefore = store.getState().selectedClipIds;
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(icon).toHaveFocus();
    expect(icon).toHaveAttribute("aria-expanded", "false");
    expect(store.getState().selectedClipIds).toBe(selectedBefore);
  });

  it("creation default comes from the track, not its position", async () => {
    const store = await setup();
    expect(defaultRole(trackOf(store, "t-v1"))).toBe("video");
    expect(defaultRole(trackOf(store, "t-v2"))).toBe("overlay");
    expect(defaultRole({ ...trackOf(store, "t-a1"), role: "music" })).toBe("audio");
  });

  it("Reset to automatic restores the creation role even after the tracks are rearranged", async () => {
    const store = await setup();
    // Rearrange: move V2 below V1, then change V2's role and colour.
    act(() =>
      store.setState((st) => {
        const seq = st.project!.sequence;
        const [v2, v1, a1] = [seq.tracks[0]!, seq.tracks[1]!, seq.tracks[2]!];
        return { project: { ...st.project!, sequence: { ...seq, tracks: [v1, v2, a1] } } };
      }),
    );
    await act(async () => store.getState().edit({ type: "track", trackId: "t-v2", patch: { role: "title", color: "rose" } }, "Changed V2"));
    fireEvent.click(screen.getByRole("button", { name: "Track V2 role and colour" }));
    await act(async () => fireEvent.click(screen.getByText("Reset to automatic")));
    // V2 is now the bottom picture track, but it was created as Inset, so it returns to Inset.
    expect(trackOf(store, "t-v2").role).toBe("overlay");
    expect(trackOf(store, "t-v2").color).toBeNull();
  });
});

describe("Solo", () => {
  it("lives in the track menu and changes what is heard", async () => {
    const store = await setup();
    fireEvent.click(screen.getByRole("button", { name: "Track A1 role and colour" }));
    const solo = within(screen.getByRole("menu")).getByRole("menuitem", { name: "Solo" });
    expect(solo).toHaveAttribute("title", "Hear only this track");
    await act(async () => fireEvent.click(solo));
    fireEvent.click(screen.getByRole("button", { name: "Track A1 role and colour" }));
    expect(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Stop solo" })).toBeInTheDocument();
    expect(trackOf(store, "t-a1").soloed).toBe(true);
    // The header shows it: a dot on the volume button.
    expect(screen.getByRole("button", { name: "Mute A1" }).querySelector("[class*=soloDot]")).not.toBeNull();
    expect(isAudible(store.getState().project!.sequence, "t-a1")).toBe(true);
    // Mute wins over solo, and the clip dims.
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Mute A1" })));
    expect(isAudible(store.getState().project!.sequence, "t-a1")).toBe(false);
    expect(clip(/^interview-b\.mp4, A1/)).toHaveAttribute("data-dim");
    expect(screen.getByRole("button", { name: "Unmute A1" })).toHaveAttribute("aria-pressed", "true");
  });

  it("video tracks have an eye, sound tracks a speaker, both a lock in their menu; only sound tracks offer Solo", async () => {
    await setup();
    expect(screen.getByRole("button", { name: "Hide V1" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Mute A1" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Solo/ })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Track V1 role and colour" }));
    expect(within(screen.getByRole("menu")).queryByRole("menuitem", { name: "Solo" })).toBeNull();
    expect(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Lock" })).toBeInTheDocument();
  });
});

describe("Pick on timeline", () => {
  async function picking() {
    const store = await setup();
    act(() => store.getState().seek(100));
    act(() => store.getState().selectClips(["c-street"]));
    act(() => store.getState().startPick());
    expect(store.getState().picking).not.toBeNull();
    return store;
  }
  const refs = (store: Awaited<ReturnType<typeof setup>>) => store.getState().chats.find((c) => c.id === store.getState().activeChatId)!.draftReferences;

  it("shows the hint and clicking a clip adds a reference without selecting or seeking", async () => {
    const store = await picking();
    expect(screen.getByText("Pick a clip or drag a range · Esc to cancel")).toBeInTheDocument();
    // Locked tracks can still be picked: picking isn't an edit.
    await act(async () => store.getState().edit({ type: "track", trackId: "t-v2", patch: { locked: true } }, "Locked V2"));
    const productClip = clip(/product\.mp4, V2/);
    fireEvent.pointerDown(productClip, { button: 0, clientX: 500, clientY: 10 });
    fireEvent.pointerUp(window, { button: 0, clientX: 500, clientY: 10 });
    expect(store.getState().picking).toBeNull();
    expect(refs(store).map((r) => r.target)).toEqual([{ kind: "clip", clipId: "c-product", label: "product.mp4", trackRef: "V2", start: 360, end: 600 }]);
    expect(store.getState().selectedClipIds).toEqual(["c-street"]);
    expect(store.getState().frame).toBe(100);
    expect(trackOf(store, "t-v2").color).toBeNull();
    expect(screen.queryByText(/Esc to cancel/)).not.toBeInTheDocument();
  });

  it("clicking a track's role icon picks the track instead of opening the menu", async () => {
    const store = await picking();
    fireEvent.click(screen.getByRole("button", { name: "Pick track A1" }));
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(refs(store).map((r) => r.target)).toEqual([{ kind: "track", trackId: "t-a1", label: "A1" }]);
  });

  it("Esc cancels without touching selection, playhead or draft", async () => {
    const store = await picking();
    act(() => store.getState().setDraft("Cut the pause in @"));
    const draft = store.getState().chats[0]!.draft;
    fireEvent.keyDown(window, { key: "Escape" });
    expect(store.getState().picking).toBeNull();
    expect(store.getState().selectedClipIds).toEqual(["c-street"]);
    expect(store.getState().frame).toBe(100);
    expect(store.getState().chats[0]!.draft).toBe(draft);
    expect(refs(store)).toEqual([]);
  });

  it("dragging across the ruler picks a range; a plain click is ignored", async () => {
    const store = await picking();
    const ruler = document.querySelector<HTMLElement>("[data-time-area]")!;
    fireEvent.pointerDown(ruler, { button: 0, clientX: 300 });
    fireEvent.pointerUp(window, { button: 0, clientX: 300 });
    expect(store.getState().picking).not.toBeNull();
    expect(store.getState().frame).toBe(100);

    fireEvent.pointerDown(ruler, { button: 0, clientX: 300 });
    fireEvent.pointerMove(window, { clientX: 400 });
    expect(screen.getByText(/^\d+:\d\d–\d+:\d\d · [\d.]+ s$/)).toBeInTheDocument();
    fireEvent.pointerUp(window, { button: 0, clientX: 400 });
    expect(store.getState().picking).toBeNull();
    const target = refs(store)[0]!.target;
    expect(target.kind).toBe("range");
    if (target.kind === "range") expect(target.end).toBeGreaterThan(target.start);
    expect(store.getState().frame).toBe(100);
  });

  it("ruler-drag maths", () => {
    expect(rulerPickRange(420, 330, 30, 40)).toEqual({ kind: "range", start: 330, end: 420, label: "0:11–0:14" });
    expect(rulerPickRange(330, 330, 30, 40)).toBeNull();
    expect(rulerPickRange(330, 331, 30, 1)).toBeNull();
    expect(rangeReadout(330, 420, 30)).toBe("0:11–0:14 · 3 s");
    expect(rangeReadout(330, 375, 30)).toBe("0:11–0:12 · 1.5 s");
  });
});

describe("Track menu colour swatches", () => {
  it("ring the selected swatch thinly without changing its footprint, and keep focus distinct", async () => {
    await setup();
    fireEvent.click(screen.getByRole("button", { name: "Track V1 role and colour" }));
    const selected = screen.getAllByRole("menuitemradio").filter((el) => el.closest('[aria-labelledby^="color-h-"]') && el.getAttribute("aria-checked") === "true");
    expect(selected).toHaveLength(1);
    // A thin ring 2 px out, drawn with box-shadow: no border, width, height or margin change.
    const ring = rule('.swatch[aria-checked="true"]');
    expect(ring).toMatch(/box-shadow:\s*0 0 0 2px var\(--color-popover\),\s*0 0 0 3\.5px var\(--color-text\)/);
    expect(ring).not.toMatch(/border|width|height|margin|padding/);
    // Keyboard focus is the global ring (decision 0040), pushed outside the selected ring.
    expect(rule(".swatch")).toMatch(/--focus-ring-offset:\s*2px/);
    expect(ring).toMatch(/--focus-ring-offset:\s*5px/);
  });
});

describe("Delete track", () => {
  const openMenu = (ref: string) => fireEvent.click(screen.getByRole("button", { name: `Track ${ref} role and colour` }));
  const tracks = (store: Awaited<ReturnType<typeof setup>>) => store.getState().project!.sequence.tracks.map((t) => t.ref);

  it("sits at the bottom after a separator, destructive, and in the keyboard order", async () => {
    await setup();
    openMenu("V2");
    const menu = screen.getByRole("menu");
    const del = within(menu).getByRole("menuitem", { name: "Delete track and 3 clips" });
    expect(del.previousElementSibling).toHaveAttribute("role", "separator");
    expect(menu.lastElementChild).toBe(del);
    expect(del).toHaveAttribute("data-danger");
    fireEvent.keyDown(menu, { key: "End" });
    expect(del).toHaveFocus();
  });

  it("deletes the track and its clips in one edit; one undo restores track, clips, settings and position", async () => {
    const store = await setup();
    await act(async () => store.getState().edit({ type: "track", trackId: "t-v2", patch: { color: "rose", hidden: true } }, "set"));
    const before = store.getState().project!.sequence;
    openMenu("V2");
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Delete track and 3 clips" })));
    expect(screen.queryByRole("menu")).toBeNull();
    expect(tracks(store)).toEqual(["V1", "A1", "A2"]);
    expect(store.getState().project!.sequence.clips.some((c) => c.trackId === "t-v2")).toBe(false);
    expect(store.getState().toast?.text).toBe("Deleted V2 and 3 clips");
    // Focus stays in the timeline, on the next track's icon.
    expect(screen.getByRole("button", { name: "Track V1 role and colour" })).toHaveFocus();
    await act(async () => void (await store.getState().undo()));
    expect(store.getState().project!.sequence).toEqual(before);
  });

  it("keeps a linked partner's clip on its own track and removes the link", async () => {
    const store = await setup();
    openMenu("V1");
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Delete track and 3 clips" })));
    const sound = store.getState().project!.sequence.clips.find((c) => c.id === "c-interview-a")!;
    expect(sound.trackId).toBe("t-a1");
    expect(sound).not.toHaveProperty("linkId");
  });

  it("deletes an empty track immediately", async () => {
    const store = await setup();
    await act(async () => store.getState().edit({ type: "delete", clipIds: ["c-product", "c-title", "c-still"] }, "clear"));
    openMenu("V2");
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Delete track" })));
    expect(tracks(store)).toEqual(["V1", "A1", "A2"]);
  });

  it("is unavailable on a locked track, with the reason", async () => {
    const store = await setup();
    openMenu("V2");
    await act(async () => fireEvent.click(screen.getByRole("menuitem", { name: "Lock" })));
    openMenu("V2");
    const del = screen.getByRole("menuitem", { name: "Delete track and 3 clips" });
    expect(del).toHaveAttribute("aria-disabled", "true");
    expect(del).toHaveAccessibleDescription("V2 is locked. Unlock it to delete it.");
    // No help paragraph in the menu: the reason is the tooltip.
    expect(del).toHaveAttribute("title", "V2 is locked. Unlock it to delete it.");
    await act(async () => fireEvent.click(del));
    expect(tracks(store)).toEqual(["V2", "V1", "A1", "A2"]);
  });

  it("shows the client's reason when the client can't delete that track (engine: tracks between others)", async () => {
    const why = "The engine can't remove a track between others yet";
    class MiddleRefused extends FixtureClient {
      unsupportedEdit(op: EditOp) {
        return op.type === "removeTrack" && op.trackId === "t-v1" ? why : null;
      }
    }
    const store = createEditorStore(new MiddleRefused());
    await store.getState().openProject("p-walkthrough");
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    openMenu("V1");
    const del = screen.getByRole("menuitem", { name: "Delete track and 3 clips" });
    expect(del).toHaveAttribute("aria-disabled", "true");
    expect(del).toHaveAccessibleDescription(why);
    // The store refuses it too, whoever asks.
    await act(async () => store.getState().edit({ type: "removeTrack", trackId: "t-v1" }, "x"));
    expect(store.getState().toast?.text).toBe(why);
    expect(tracks(store)).toEqual(["V2", "V1", "A1", "A2"]);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    openMenu("V2");
    expect(screen.getByRole("menuitem", { name: "Delete track and 3 clips" })).not.toHaveAttribute("aria-disabled");
  });
});

describe("styles", () => {
  // An undefined CSS-module class renders as class="undefined" and silently loses its look (the old .menuHelp).
  it.each([
    ["TrackMenu.tsx", "TrackMenu"],
    ...["Timeline.tsx", "TrackHead.tsx", "TimelineToolbar.tsx", "ClipView.tsx", "Ruler.tsx", "LayerRows.tsx", "CaptionLane.tsx", "EmptyBed.tsx"].map((f) => [f, "Timeline"]),
  ])("every class %s uses exists in %s.module.css", (file, sheet) => {
    const css = readFileSync(`src/features/timeline/${sheet}.module.css`, "utf8");
    const used = [...new Set([...readFileSync(`src/features/timeline/${file}`, "utf8").matchAll(/styles\.(\w+)/g)].map((m) => m[1]!))];
    expect(used.length).toBeGreaterThan(0);
    expect(used.filter((name) => !new RegExp(`\\.${name}(?![\\w-])`).test(css))).toEqual([]);
  });
});
