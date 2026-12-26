import { expect, it } from "vitest";
import { assetOf, clipName, madeSeconds } from "../../../domain/clips";
import { heardByEngine, mixAt } from "../../../domain/mix";
import { clampTrim } from "../../../features/timeline/editMath";
import { missingOriginals } from "../../../features/export/exportMath";
import { enginePeaks } from "../../peakSource";
import { EngineClient } from "../engineClient";
import type { EngineClip } from "../wire";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const [MADE, OUTSIDE] = ["c".repeat(64), "b".repeat(64)];
const hit = (more: Partial<EngineClip> = {}): EngineClip => ({ id: "hit", media: MADE, stream: "audio", track: 0, start: "1", source_in: "0", duration: "7/4", sound: { name: "impact", hash: "d".repeat(64), params: { hard: 0.5, weight: 0.8049 } }, ...more });

/** A film whose only file lies outside its folder, and has not been allowed. */
async function open(...clips: EngineClip[]) {
  const t = new FakeTransport();
  t.responder = (msg) => {
    if (msg.method === "initialize") return initResult(msg.id!);
    if (msg.params?.name === "media_peaks") return toolResult(msg.id!, { has_audio: true, bins_per_second: 1000, peaks: btoa("\x00\x40"), source_start: "0", duration_s: 1.75 });
    if (msg.params?.name !== "project_status") return undefined;
    return toolResult(msg.id!, {
      contract: "0", revision: 1, head_revision: 1, state_hash: "1",
      state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips }, moments: [{ id: "end", at: "2", follows: { cut: { clip: "hit", edge: "end" } } }] },
      media: [{ hash: OUTSIDE, name: "out.wav", path: "E:/films/out.wav", bytes: 1, audio: { sample_rate: 48000, channels: 2, samples: 48000, codec: "pcm_s16le", start: "0", end: "1" } }],
      branches: [{ name: "main", tip: 1, can_undo: false, can_redo: false }],
    });
  };
  const client = new EngineClient(t, "C:/w", { mediaPresent: async () => true, now: () => 1, mediaUrl: (p: string) => p, outsideMedia: async (_p, paths) => paths.map(() => ({ state: "ask", network: false })) } as ConstructorParameters<typeof EngineClient>[2]);
  await client.connect();
  return { t, client, project: await client.openProject("p.toma") };
}

it("lets a film with a made sound through, and none that only calls a file one", async () => {
  expect((await open(hit())).client.livePicture("p.toma")).not.toBeNull();
  // Listed among the project's files, it is asked about like any other.
  expect((await open(hit({ media: OUTSIDE }))).client.livePicture("p.toma")).toBeNull();
  // Neither made nor known.
  const { sound: _, ...unknown } = hit();
  expect((await open(unknown)).client.livePicture("p.toma")).toBeNull();
  // Its name in the place of a hash: the engine would find the file by that.
  expect((await open(hit({ media: "out.wav" }))).client.livePicture("p.toma")).toBeNull();
  // A picture is never made.
  expect((await open(hit({ stream: "video" }))).client.livePicture("p.toma")).toBeNull();
  // A matte is a file too.
  expect((await open(hit({ mask: { matte: OUTSIDE } }))).client.livePicture("p.toma")).toBeNull();
  // Beside a file that isn't allowed.
  expect((await open(hit(), hit({ id: "file", media: OUTSIDE, sound: undefined as never, start: "5" }))).client.livePicture("p.toma")).toBeNull();
});

it("calls the clip after its sound, and says what it is set to", async () => {
  const { project } = await open(hit());
  const [clip] = project.sequence.clips;
  expect(clipName(project.media, clip!)).toBe("Impact");
  expect(clip!.made!.params).toEqual([{ name: "Hard", value: "0.5" }, { name: "Weight", value: "0.8" }]);
  expect(project.sequence.moments![0]!.follows).toBe("the end of Impact");
  expect(missingOriginals(project)).toEqual([]);
});

it("knows how far it can be drawn out once its levels are read", async () => {
  const { t, project } = await open(hit());
  const clip = project.sequence.clips[0]!;
  const asset = () => assetOf(project.media, clip)!;
  madeSeconds.delete(MADE);
  expect(clampTrim(clip, "end", 20, asset().duration)).toBe(20);
  await enginePeaks.get(asset().url!)!();
  expect(t.sent.at(-1)!.params).toMatchObject({ name: "media_peaks", arguments: { media: MADE, end_s: 30 } });
  expect(asset()).toBe(asset());
  // 1.75 s is 52.5 frames of 30: it has them all already.
  expect(clampTrim({ ...clip, duration: 40 }, "end", 20, asset().duration)).toBe(13);
});

it("has its levels though a file beside it isn't allowed yet, and none by the name of a file", async () => {
  enginePeaks.clear();
  await open(hit({ media: "out.wav" }));
  expect(enginePeaks.size).toBe(0);
  await open(hit(), hit({ id: "file", media: OUTSIDE, sound: undefined as never, start: "5" }));
  expect(enginePeaks.size).toBe(1);
});

it("asks for the levels of as much of one that beats on as the clip plays", async () => {
  const at = async (more: Partial<EngineClip>) => (await open(hit(more))).project.sequence.clips[0]!.made!.asset.url!.split("/").at(-1);
  expect(await at({ duration: "31" })).toBe("60");
  expect(await at({ duration: "16", speed: "2" })).toBe("60");
  expect(await at({ duration: "10", source_in: "50" })).toBe("60");
});

it("is heard through the engine, and so is a file with effects on its sound", async () => {
  const { project } = await open(hit());
  expect(heardByEngine(project.sequence)).toBe(true);
  expect(mixAt(project.sequence, project.media, 40).voices).toEqual([]);
  const file = (effects?: EngineClip["effects"]) => hit({ media: OUTSIDE, sound: undefined as never, ...(effects ? { effects } : {}) });
  const heard = async (clip: EngineClip) => {
    const { project: p } = await open(clip);
    return [heardByEngine(p.sequence), mixAt(p.sequence, p.media, 40).voices.length];
  };
  expect(await heard(file())).toEqual([false, 1]);
  expect(await heard(file([{ id: "p", effect: "phone" }] as never))).toEqual([true, 0]);
  expect(await heard(file([{ id: "p", effect: "phone", bypass: true }] as never))).toEqual([false, 1]);
});
