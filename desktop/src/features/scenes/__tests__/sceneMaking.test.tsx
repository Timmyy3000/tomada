import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { FootageLeft } from "../../../adapter/client";
import { FixtureClient } from "../../../adapter/fixtureClient";
import type { Project, Sequence } from "../../../domain/types";
import { scenesIn } from "../../../domain/scenes";
import { sceneOf } from "../../../domain/versions";
import { createEditorStore, StoreContext } from "../../../state/store";
import { putSceneFilm, sceneIdOf } from "../../../test/sceneFilm";
import { Timeline } from "../../timeline/Timeline";

const s = (seconds: number) => seconds * 30;

async function setup(change?: (film: Sequence, client: FixtureClient) => void) {
  const client = new FixtureClient();
  const id = putSceneFilm(client, ({ film }) => {
    // Two clips of files with a sound, a picture over them, and a caption and a title over all of it, behind the scenes.
    const clip = (id: string, trackId: string, from: number, to: number, assetId: string, more = {}) => ({ id, trackId, assetId, start: s(from), sourceIn: 0, duration: s(to - from), ...more });
    film.sequence.clips.push(
      clip("one", "t-V1", 900, 905, "film-1", { still: true, linkId: "pair" }),
      clip("one-sound", "t-A1", 900, 905, "gulls", { linkId: "pair" }),
      clip("two", "t-V1", 905, 912, "film-2", { still: true }),
    );
    film.sequence.layers!.push({ ...film.sequence.layers![0]!, id: "over", start: s(901), end: s(910) });
    change?.(film.sequence, client);
  });
  const store = createEditorStore(client);
  await store.getState().openProject(id);
  render(
    <StoreContext.Provider value={store}>
      <Timeline />
    </StoreContext.Provider>,
  );
  const now = () => store.getState();
  const seq = () => now().project!.sequence;
  return { client, id, store, now, seq, user: userEvent.setup({ delay: null }) };
}
const block = (id: string) => document.querySelector<HTMLElement>(`[data-clip-id="${id}"]`)!;
const last = (seq: Sequence) => scenesIn(seq).at(-1)!;

describe("a scene made of what is selected", () => {
  it("takes its place with its sound, leaves what wasn't selected, and is one step", async () => {
    const { now, seq, user } = await setup();
    const before = seq();
    act(() => now().selectClips(["one", "one-sound", "two"]));
    fireEvent.contextMenu(block("two"), { button: 2 });
    await user.click(screen.getByRole("menuitem", { name: /^Make a scene/ }));
    await waitFor(() => expect(seq().scenes).toHaveLength(17));
    const { clip, scene, n } = last(seq());
    expect([n, clip.start, clip.duration, scene.name, scene.runs, scene.clips, scene.sounds]).toEqual([17, s(900), s(12), "harbour-1", s(12), 2, 1]);
    expect(seq().clips.some((c) => ["one", "one-sound", "two"].includes(c.id))).toBe(false);
    // The title over them stays in the film; the scene is what is selected now, and its sound with it.
    expect(seq().layers!.some((l) => l.id === "over")).toBe(true);
    expect(now().selectedClipIds).toHaveLength(2);
    await act(async () => void (await now().openScene(scene.id)));
    expect(seq().clips.map((c) => [c.id, c.start])).toEqual([["one", 0], ["one-sound", 0], ["two", s(5)]]);
    await act(async () => void (await now().openScene(null)));
    await act(async () => void (await now().undo()));
    expect(seq().clips.map((c) => c.id)).toEqual(before.clips.map((c) => c.id));
  });

  it("is made of a whole group, with its captions and titles, and has its name", async () => {
    const { now, seq } = await setup((film) => {
      for (const c of film.clips) if (["one", "one-sound", "two"].includes(c.id)) c.group = "Ending";
      film.layers!.find((l) => l.id === "over")!.group = "Ending/Titles";
      film.captions!.cues.push({ id: "said", start: s(902), end: s(904), text: "The end", group: "Ending" });
    });
    act(() => now().selectPart("Ending"));
    fireEvent.keyDown(document.body, { key: "g", ctrlKey: true, altKey: true });
    await waitFor(() => expect(seq().scenes).toHaveLength(17));
    const { scene } = last(seq());
    expect([scene.name, scene.layers]).toEqual(["Ending", 1]);
    expect(seq().captions!.cues.some((c) => c.id === "said")).toBe(false);
    await act(async () => void (await now().openScene(scene.id)));
    expect([seq().layers!.map((l) => [l.id, l.start]), seq().captions!.cues.map((c) => c.start)]).toEqual([[["over", s(1)]], [s(2)]]);
  });

  it("isn't made, with the reason, of a scene, of sound alone, or around something that stays", async () => {
    const { now, seq } = await setup((film) => {
      film.tracks.unshift({ ...film.tracks[0]!, id: "t-V3", ref: "V3" }, { ...film.tracks[0]!, id: "t-V2", ref: "V2" });
      film.clips.push({ id: "top", trackId: "t-V3", assetId: "film-4", still: true, start: s(900), sourceIn: 0, duration: s(5) }, { id: "mid", trackId: "t-V2", assetId: "film-5", still: true, start: s(902), sourceIn: 0, duration: s(5) });
    });
    const tries = async (ids: string[]) => {
      act(() => now().selectClips(ids));
      await act(async () => void (await now().makeScene()));
      return now().toast?.text;
    };
    expect(await tries(["c-3"])).toBe("A scene can’t hold another scene yet. Leave the scenes out of the selection.");
    expect(await tries(["v-1"])).toBe("A scene needs something to see. Select a video or a picture as well.");
    expect(await tries(["one", "one-sound", "top"])).toBe("harbour-5.jpg lies among them and isn’t selected. Select it too, or move it away.");
    expect(seq().scenes).toHaveLength(16);
  });
});

describe("a scene taken apart", () => {
  it("is a group with its name in the same place, and can be made a scene again", async () => {
    const { now, seq, user } = await setup();
    act(() => now().selectClips(["c-12"]));
    fireEvent.contextMenu(block("c-12"), { button: 2 });
    expect(screen.queryByRole("menuitem", { name: /^Speed/ })).toBeNull();
    await user.click(screen.getByRole("menuitem", { name: "Take apart" }));
    await waitFor(() => expect(seq().scenes).toHaveLength(15));
    expect(now().selectedPart).toBe("Weather");
    const mine = seq().clips.filter((c) => c.group === "Weather");
    expect([mine.length, Math.min(...mine.map((c) => c.start)), Math.max(...mine.map((c) => c.start + c.duration))]).toEqual([3, s(629), s(673)]);
    expect(seq().layers!.filter((l) => l.group === "Weather")).toHaveLength(59);
    await act(async () => void (await now().makeScene()));
    expect(scenesIn(seq())[11]).toMatchObject({ n: 12, scene: { name: "Weather", layers: 59, runs: s(44) }, clip: { start: s(629), duration: s(44) } });
  });

  it("keeps off what its place cut off, and isn't done where the film shows it twice", async () => {
    const { now, seq } = await setup((film) => {
      Object.assign(film.clips.find((c) => c.id === "c-12")!, { sourceIn: s(4), duration: s(20) });
      const first = film.clips.find((c) => c.id === "c-3")!;
      film.clips.push({ ...first, id: "c-3b", start: s(920) });
    });
    await act(async () => void (await now().takeSceneApart("c-12")));
    const mine = [...seq().clips, ...seq().layers!.map((l) => ({ ...l, duration: l.end - l.start }))].filter((c) => c.group === "Weather");
    expect(mine.every((c) => c.start >= s(629) && c.start + c.duration <= s(649))).toBe(true);
    expect(now().toast?.text).toBe("Took scene 12 apart. What was in it is a group now, without what its place cut off");
    await act(async () => void (await now().takeSceneApart("c-3")));
    expect(now().toast?.text).toBe("The film shows this scene in several places. Delete the others first.");
  });
});

describe("a project brought in as a scene", () => {
  async function dialog(change?: (client: FixtureClient) => void) {
    const all = await setup((_film, client) => {
      const projects = (client as unknown as { projects: Map<string, Project> }).projects;
      projects.set("p-slow", { ...structuredClone(projects.get("p-launch")!), id: "p-slow", name: "Slow", path: "~/Tomada/Slow.toma", sequence: { ...projects.get("p-launch")!.sequence, fps: 25 } });
      const { recents } = client as unknown as { recents: { id: string; name: string; path: string }[] };
      recents.push({ ...recents[0]!, id: "p-slow", name: "Slow", path: "~/Tomada/Slow.toma" });
      change?.(client);
    });
    act(() => all.now().seek(s(575)));
    await all.user.click(screen.getByRole("button", { name: "Add track" }));
    await all.user.click(screen.getByRole("menuitem", { name: /^Scene from a project/ }));
    return { ...all, box: await screen.findByRole("dialog", { name: "Scene from a project" }) };
  }

  it("says of each whether it fits, and comes in behind the scene under the playhead, with its files", async () => {
    const { now, seq, user, box } = await dialog();
    const slow = await within(box).findByRole("checkbox", { name: /Slow/ });
    await waitFor(() => expect(slow).toHaveTextContent("It has 25 frames a second, this film has 30."));
    expect(slow).toHaveAttribute("aria-disabled", "true");
    await user.click(slow);
    expect(slow).toHaveAttribute("aria-checked", "false");
    // Where it goes is said of something that was chosen.
    expect(within(box).queryByText(/goes? in after scene/)).toBeNull();
    const other = within(box).getByRole("checkbox", { name: /First walkthrough/ });
    await waitFor(() => expect(other).toHaveTextContent(/\d:\d\d, /));
    await user.click(other);
    expect(within(box).getByText(/^It goes in after scene 11\./)).toBeInTheDocument();
    const [media, later] = [now().project!.media.length, seq().clips.find((c) => c.id === "c-12")!.start];
    await user.click(within(box).getByRole("button", { name: "Bring in" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const made = scenesIn(seq())[11]!;
    expect([made.n, made.scene.name, made.clip.start]).toEqual([12, "First walkthrough", s(629)]);
    expect(made.scene.runs).toBe(made.clip.duration);
    expect(seq().clips.find((c) => c.id === "c-12")!.start).toBe(later + made.clip.duration);
    expect(now().project!.media.length).toBeGreaterThan(media);
    expect(now().selectedClipIds).toContain(made.clip.id);
    expect(now().toast?.text).toMatch(/^Brought in First walkthrough as a scene\. 2 clips run across it and stayed\./);
  });

  it("brings several in from files, in the order of their names, without the one that doesn't fit, as one step", async () => {
    const files = ["Part 10", "Part 2", "Part 1", "Part 3"].map((name) => ({ name, path: `D:\\Parts\\${name}.toma` }));
    const pick = vi.fn(async () => files.map((f) => f.path));
    const { now, seq, user, box } = await dialog((client) => {
      const projects = (client as unknown as { projects: Map<string, Project> }).projects;
      const from = projects.get("p-launch")!;
      for (const [i, { name, path }] of files.entries()) projects.set(name, { ...structuredClone(from), id: name, name, path, sequence: { ...structuredClone(from.sequence), ...(name === "Part 3" ? { fps: 25 } : {}), clips: from.sequence.clips.slice(0, i + 1) } });
      Object.assign(client, { pickProjectPaths: pick });
    });
    const before = structuredClone(seq());
    await user.click(within(box).getByRole("button", { name: "Choose files…" }));
    expect(await within(box).findByText("Part 3 stays out: it has 25 frames a second, this film has 30.")).toBeInTheDocument();
    expect(within(box).getAllByRole("checkbox").slice(0, 4).map((c) => [c.title.slice(9, -5), c.getAttribute("aria-checked")])).toEqual([["Part 1", "true"], ["Part 2", "true"], ["Part 3", "false"], ["Part 10", "true"]]);
    expect(within(box).getByText(/^They go in after scene 11, in order of name\./)).toBeInTheDocument();
    // Nothing goes in before it is said what stays out.
    expect(seq().scenes).toHaveLength(16);
    // One more from the list, and off again.
    const other = within(box).getByRole("checkbox", { name: /First walkthrough/ });
    await user.click(other);
    expect(await within(box).findByRole("button", { name: "Bring in 4" })).toBeEnabled();
    await user.click(other);
    await user.click(within(box).getByRole("button", { name: "Bring in 3" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const made = scenesIn(seq()).slice(11, 14);
    expect(made.map((m) => [m.n, m.scene.name])).toEqual([[12, "Part 1"], [13, "Part 2"], [14, "Part 10"]]);
    // Each as long as its film, and right behind the one before it.
    let at = s(629);
    for (const { clip, scene } of made) {
      expect([clip.start, clip.duration]).toEqual([at, scene.runs]);
      at += clip.duration;
    }
    expect(seq().clips.find((c) => c.id === "c-12")!.start).toBe(at);
    expect(now().selectedClipIds).toEqual(expect.arrayContaining(made.map((m) => m.clip.id)));
    expect(now().toast?.text).toMatch(/^Brought in 3 projects as scenes\. 2 clips run across them and stayed\./);
    await act(async () => void (await now().undo()));
    expect(seq()).toEqual(before);
  });

  describe("from another folder", () => {
    const GB = 1e9;
    /** "First walkthrough" plays two files of its own folder and one from elsewhere. */
    async function far({ room = 50 * GB, elsewhere = true } = {}) {
      const allowed = new Set<string>();
      let copy!: { onProgress: (p: { percent: number; stage: string }) => void; done: (left: FootageLeft[]) => void; signal: AbortSignal };
      const calls: unknown[] = [];
      const gone: string[] = [];
      const all = await dialog((client) => {
        const fits = client.projectFits.bind(client);
        const file = (name: string, bytes: number, away = false) => ({ hash: name, name, path: `${away ? "E:\\Stock" : "D:\\Boats\\media"}\\${name}`, bytes, elsewhere: away, network: false, allowed: allowed.has(away ? "all" : "own") });
        Object.assign(client, {
          projectFits: async (id: string, path: string) => ({ ...(await fits(id, path)), ...(path.includes("Slow") ? {} : { room, copies: [file("a.mp4", 1.2 * GB), file("b.mp4", 0.6 * GB), ...(elsewhere ? [file("gulls.wav", 0.3 * GB, true)] : [])] }) }),
          allowFootage: async (_id: string, path: string, paths: string[]) => void (calls.push(["allow", path.split("/").at(-1), paths.length]), allowed.add(paths.some((p) => p.startsWith("E:")) ? "all" : "own")),
          letGoProjects: async (_id: string, files: string[]) => void gone.push(...files),
          copyFootage: (_id: string, files: string[], o: { signal: AbortSignal; onProgress: (p: { percent: number; stage: string }) => void }) => {
            calls.push(["copy", files.length]);
            return new Promise<FootageLeft[]>((done, stop) => {
              copy = { ...o, done };
              o.signal.addEventListener("abort", () => stop(new Error("stopped")));
            });
          },
          footageDone: async (_id: string, keep: boolean) => (calls.push(["done", keep]), []),
        });
      });
      const other = within(all.box).getByRole("checkbox", { name: /First walkthrough/ });
      await waitFor(() => expect(other).toHaveTextContent(elsewhere ? /2\.1 GB to copy$/ : /1\.8 GB to copy$/));
      // Nothing of it is allowed before it is ticked.
      expect(calls).toEqual([]);
      await all.user.click(other);
      await waitFor(() => expect(calls).toHaveLength(1));
      // Looked at again with that, and its row says so.
      await waitFor(() => expect(other).toHaveTextContent(/to copy$/));
      return { ...all, other, calls, gone, copy: () => copy };
    }

    it("says how much is copied, asks for what lies elsewhere, and copies while one goes on working", async () => {
      const { now, seq, user, box, calls, gone, copy } = await far();
      expect(calls).toEqual([["allow", "First walkthrough.toma", 2]]);
      expect(await within(box).findByText("3 files, 2.1 GB, will be copied into this film’s folder.")).toBeInTheDocument();
      await user.click(within(box).getByRole("button", { name: "Bring in" }));
      const question = await screen.findByRole("dialog", { name: "Allow these files?" });
      expect(within(question).getByText("E:\\Stock\\gulls.wav")).toBeInTheDocument();
      expect(within(question).queryByText(/a\.mp4/)).toBeNull();
      await user.click(within(question).getByRole("button", { name: "Allow file" }));
      await waitFor(() => expect(calls.at(-1)).toEqual(["copy", 1]));
      expect(screen.queryByRole("dialog")).toBeNull();
      act(() => copy().onProgress({ percent: 57.2, stage: "" }));
      expect(now().toast).toMatchObject({ text: "Copying 1.2 of 2.1 GB", cancellable: true });
      // What is being copied may still be read, and nothing else the window looked at.
      expect([gone.length > 0, gone.some((f) => f.includes("First walkthrough"))]).toEqual([true, false]);
      // Edits don't wait for it.
      await act(async () => void (await now().edit({ type: "nameScene", id: sceneIdOf(3), name: "Ice" }, "Renamed", "Rename")));
      expect(seq().scenes!.find((x) => x.id === sceneIdOf(3))!.name).toBe("Ice");
      expect(seq().scenes).toHaveLength(16);
      await act(async () => copy().done([]));
      await waitFor(() => expect(seq().scenes).toHaveLength(17));
      expect([scenesIn(seq())[11]!.scene.name, calls.at(-1), now().footage]).toEqual(["First walkthrough", ["done", true], null]);
      expect(now().toast?.text).toMatch(/^Brought in First walkthrough as a scene\./);
      expect(gone.at(-1)).toMatch(/First walkthrough/);
    });

    it("ends the leave to read of one that was just being looked at when the window closed", async () => {
      const calls: string[] = [];
      let answer!: () => void;
      const { user, box, now } = await dialog((client) =>
        void Object.assign(client, {
          lookAtProject: (_id: string, file: string) => new Promise<boolean>((r) => (calls.push("look"), (answer = () => (calls.push("looked"), r(true))), file)),
          letGoProjects: async (_id: string, files: string[]) => void calls.push(`gone ${files.length}`),
        }),
      );
      await waitFor(() => expect(calls).toEqual(["look"]));
      await user.click(within(box).getByRole("button", { name: /Close/ }));
      expect([now().sceneImport, calls]).toEqual([false, ["look"]]);
      await act(async () => answer());
      // After it, not before, and no other is looked at any more.
      await waitFor(() => expect(calls).toEqual(["look", "looked", "gone 1"]));
    });

    it("asks another computer about a project only once it is ticked", async () => {
      const looks: [string, boolean][] = [];
      const { user, box } = await dialog((client) =>
        void Object.assign(client, { lookAtProject: async (_id: string, file: string, ticked: boolean) => (looks.push([file.split("/").at(-1)!, ticked]), ticked || !file.includes("First walkthrough")) }),
      );
      const row = within(box).getByRole("checkbox", { name: /First walkthrough/ });
      await waitFor(() => expect(row).toHaveTextContent("On the network. Tick it to look at it."));
      await user.click(row);
      await waitFor(() => expect(row).toHaveTextContent(/clips?$/));
      expect(looks.filter(([f]) => f.startsWith("First"))).toEqual([["First walkthrough.toma", false], ["First walkthrough.toma", true]]);
    });

    it("leaves out what isn't allowed, and stops without a trace", async () => {
      const { now, seq, user, box, other, calls } = await far();
      await user.click(within(box).getByRole("button", { name: "Bring in" }));
      await user.click(within(await screen.findByRole("dialog", { name: "Allow these files?" })).getByRole("button", { name: "Don’t allow" }));
      // Said once, in its row, which keeps its empty box.
      expect(await screen.findByText(/It plays files that you didn’t allow\./)).toBeInTheDocument();
      expect(screen.getByRole("checkbox", { name: /First walkthrough/ })).not.toBeChecked();
      expect(screen.getByRole("checkbox", { name: /First walkthrough/ })).not.toHaveAttribute("aria-disabled");
      expect(screen.getByRole("button", { name: "Bring in" })).toBeDisabled();
      expect(calls).toHaveLength(1);
      // Clicked again, it is asked about again.
      await user.click(screen.getByRole("checkbox", { name: /First walkthrough/ }));
      await user.click(screen.getByRole("button", { name: "Bring in" }));
      await user.click(within(await screen.findByRole("dialog", { name: "Allow these files?" })).getByRole("button", { name: "Allow file" }));
      await waitFor(() => expect(calls.at(-1)).toEqual(["copy", 1]));
      await act(async () => now().cancelFootage());
      await waitFor(() => expect(calls.at(-1)).toEqual(["done", false]));
      expect([now().toast?.text, seq().scenes!.length, now().footage]).toEqual(["Stopped. Nothing was brought in.", 16, null]);
      expect(other).toBeDefined();
    });

    it("says when there is no room, before anything is copied", async () => {
      const { box } = await far({ room: 1.4 * GB, elsewhere: false });
      expect(await within(box).findByText("This needs 1.8 GB, and 1.4 GB is free on this film’s drive. Make room first.")).toBeInTheDocument();
      expect(within(box).getByRole("button", { name: "Bring in" })).toBeDisabled();
    });

    /** Brings it in as far as the copying. */
    async function copying() {
      const all = await far({ elsewhere: false });
      await all.user.click(within(all.box).getByRole("button", { name: "Bring in" }));
      await waitFor(() => expect(all.calls.at(-1)).toEqual(["copy", 1]));
      return all;
    }
    const gone = "a.mp4 isn’t there any more.";

    it("leaves out one whose file went meanwhile, and says so", async () => {
      const { now, seq, copy } = await copying();
      await act(async () => copy().done([{ file: now().recents.find((r) => r.name === "First walkthrough")!.path, why: gone }]));
      await waitFor(() => expect(now().footage).toBeNull());
      expect([now().toast?.text, seq().scenes!.length]).toEqual([`Nothing was brought in. First walkthrough stayed out: ${gone}`, 16]);
    });

    it("stops when another film is opened, and says so there", async () => {
      const { now, calls } = await copying();
      await act(async () => void (await now().openProject("p-launch")));
      await waitFor(() => expect(now().footage).toBeNull());
      expect([now().project!.id, calls.at(-1)]).toEqual(["p-launch", ["done", false]]);
      expect(now().toast?.text).toMatch(/^Copying into .+ was stopped\. Nothing was brought in\.$/);
      expect(localStorage.getItem("tomada.copying")).toBe("");
    });

    it("stops when Tomada closes, and the next start says so", async () => {
      const { now, seq } = await copying();
      await act(async () => void (await now().cancelFootage(true)));
      expect([now().toast, seq().scenes!.length]).toEqual([null, 16]);
      const next = createEditorStore(new FixtureClient());
      expect(next.getState().toast?.text).toMatch(/^Copying into .+ was stopped\. Nothing was brought in\.$/);
      expect(createEditorStore(new FixtureClient()).getState().toast).toBeNull();
    });

    it("goes on while one is in a scene, or on Home", async () => {
      const { now, copy } = await copying();
      await act(async () => void (await now().openScene(sceneIdOf(3))));
      act(() => now().goHome());
      await act(async () => copy().done([]));
      await waitFor(() => expect(now().footage).toBeNull());
      expect([now().screen, now().project!.sequence.scenes!.length]).toEqual(["home", 17]);
    });
  });

  it("starts an empty film with them, in the size and rate of the first, as one step", async () => {
    const client = new FixtureClient();
    putSceneFilm(client);
    const { projects } = client as unknown as { projects: Map<string, Project> };
    const from = projects.get("p-launch")!;
    const files = ["Part 1", "Part 2", "Part 3"].map((name) => `D:\\Parts\\${name}.toma`);
    for (const [i, path] of files.entries()) projects.set(path, { ...structuredClone(from), id: path, path, sequence: { ...structuredClone(from.sequence), fps: 24, frame: { ...from.sequence.frame, width: i === 2 ? 640 : 1280, height: i === 2 ? 360 : 720 } } });
    Object.assign(client, { pickProjectPaths: async () => files });
    const store = createEditorStore(client);
    const { id } = await client.createProject({ name: "Whole", folder: client.defaultFolder });
    await store.getState().openProject(id);
    render(
      <StoreContext.Provider value={store}>
        <Timeline />
      </StoreContext.Provider>,
    );
    const user = userEvent.setup({ delay: null });
    const seq = () => store.getState().project!.sequence;
    const [fps, frame] = [seq().fps, seq().frame];
    expect([fps, frame.width]).not.toEqual([24, 1280]);
    await user.click(screen.getByRole("button", { name: "Scene from a project…" }));
    const box = await screen.findByRole("dialog", { name: "Scene from a project" });
    await user.click(within(box).getByRole("button", { name: "Choose files…" }));
    expect(await within(box).findByText("Part 3 stays out: it is 640 × 360, Part 1 is 1280 × 720.")).toBeInTheDocument();
    expect(within(box).getByText("The film gets the size of Part 1: 1280 × 720, 24 frames a second.")).toBeInTheDocument();
    expect(within(box).getByText(/^They go in at the start, in order of name\./)).toBeInTheDocument();
    await user.click(within(box).getByRole("button", { name: "Bring in 2" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect([seq().fps, seq().frame.width, seq().frame.height]).toEqual([24, 1280, 720]);
    const made = scenesIn(seq());
    expect(made.map(({ scene, clip }) => [scene.name, clip.start, clip.duration])).toEqual([["Part 1", 0, made[0]!.scene.runs], ["Part 2", made[0]!.scene.runs, made[1]!.scene.runs]]);
    await act(async () => void (await store.getState().undo()));
    expect([seq().fps, seq().frame, seq().clips]).toEqual([fps, frame, []]);
  });

  it("says of a project that runs past its target, and of effects that wait to be allowed, before and after", async () => {
    const { now, user, box } = await dialog((client) => {
      const fits = client.projectFits.bind(client);
      Object.assign(client, { allowEffects: async () => {}, projectFits: async (id: string, file: string) => ({ ...(await fits(id, file)), ...(file.includes("Slow") ? {} : { over: 2, effects: ["ck_kitchen"] }) }) });
    });
    const other = within(box).getByRole("checkbox", { name: /First walkthrough/ });
    await waitFor(() => expect(other).toHaveTextContent(/\d:\d\d, .*, 2 s past its target$/));
    await user.click(other);
    expect(within(box).getByText("First walkthrough runs 2 s past its target length. Nothing is cut.")).toBeInTheDocument();
    expect(within(box).getByText("ck_kitchen is an effect from another computer. You’ll be asked about it afterwards.")).toBeInTheDocument();
    await user.click(within(box).getByRole("button", { name: "Bring in" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // The viewer asks where the playhead is then, and lets one go on without an answer.
    expect(now().effectsAsk).toEqual({ projectId: now().project!.id, frame: now().frame });
  });

  it("waits until each chosen one was looked at, and says when none of them fits", async () => {
    let answer!: () => void;
    const { user, box } = await dialog((client) => {
      const fits = client.projectFits.bind(client);
      Object.assign(client, { pickProjectPaths: async () => ["D:\\Parts\\Gone.toma"], projectFits: async (id: string, file: string) => (file.includes("Gone") && (await new Promise<void>((r) => (answer = r))), fits(id, file)) });
    });
    await user.click(within(box).getByRole("button", { name: "Choose files…" }));
    await waitFor(() => expect(answer).toBeDefined());
    expect(within(box).getByRole("button", { name: "Bring in" })).toBeDisabled();
    await act(async () => answer());
    expect(await within(box).findByText("Gone stays out: it couldn’t be read.")).toBeInTheDocument();
    expect(within(box).getByRole("button", { name: "Bring in" })).toBeDisabled();
  });
});

it("offers none of it inside a scene, or with a client that can't", async () => {
  const { now, user } = await setup();
  await act(async () => void (await now().openScene(sceneIdOf(12))));
  expect(sceneOf(now().project!.id)).toBe(sceneIdOf(12));
  await user.click(screen.getByRole("button", { name: "Add track" }));
  expect(screen.queryByRole("menuitem", { name: /scene/i })).toBeNull();
  await user.keyboard("{Escape}");
  act(() => now().selectClips(["p1"]));
  fireEvent.contextMenu(block("p1"), { button: 2 });
  expect(screen.queryByRole("menuitem", { name: /scene/i })).toBeNull();
});
