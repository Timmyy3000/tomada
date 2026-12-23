import { afterEach, describe, expect, it } from "vitest";
import type { MediaAsset } from "../../domain/types";
import { nodeModule } from "../engine/__tests__/nodeTransport";
import { toMediaAsset } from "../engine/mapping";
import { rational } from "../engine/time";
import {
  codecVerdict,
  errorVerdict,
  forgetUnplayable,
  mediaStackVersion,
  metadataVerdict,
  playVerdict,
  reportUnplayable,
  unplayableOf,
  type CanPlay,
} from "../playability";
import { matroskaTracks, sniffTracks } from "../probe";

afterEach(() => forgetUnplayable());

/** Like WebView2 without the HEVC extension: H.264/AAC/Opus yes, HEVC and Dolby sound no. */
const webview2: CanPlay = (t) => (/hvc1|ac-3|ec-3/.test(t) ? "" : "probably");

const video = (extra: Partial<MediaAsset> = {}): MediaAsset => ({
  id: "m1",
  name: "episode.mkv",
  kind: "video",
  duration: 300,
  hasAudio: true,
  url: "blob:e",
  status: "ready",
  addedAt: 0,
  ...extra,
});

async function fixture(name: string): Promise<File> {
  const fs = await nodeModule<{ readFileSync(p: string): Uint8Array<ArrayBuffer> }>("node:fs");
  const proc = (globalThis as unknown as { process: { cwd(): string } }).process;
  return new File([fs.readFileSync(`${proc.cwd()}/src/adapter/__tests__/fixtures/${name}`)], name);
}

describe("codecs from the container", () => {
  it("reads MP4 sample entries", async () => {
    expect(await sniffTracks(await fixture("sound.mp4"))).toEqual({ hasAudio: true, codecs: { video: "h264", audio: "aac" } });
    expect(await sniffTracks(await fixture("silent.mp4"))).toEqual({ hasAudio: false, codecs: { video: "h264" } });
  });

  it("reads Matroska codec ids (a 1 s HEVC + E-AC-3 .mkv made with ffmpeg)", async () => {
    const mkv = await fixture("hevc-eac3.mkv");
    expect(await sniffTracks(mkv)).toEqual({ hasAudio: true, codecs: { video: "hevc", audio: "eac3" } });
    expect(matroskaTracks(new TextEncoder().encode("not matroska"))).toBeNull();
  });

  it("takes the engine's codecs as they are", () => {
    const m = toMediaAsset(
      {
        hash: "h",
        name: "a.mkv",
        path: "a.mkv",
        bytes: 1,
        video: { width: 1920, height: 1080, frame_rate: "24/1", frames: 24, start: "0/1", end: "1/1", codec: "hevc" },
        audio: { sample_rate: 48000, channels: 2, samples: 48000, start: "0/1", end: "1/1", codec: "eac3" },
      },
      rational(24n),
      { addedAt: 0, root: "/r" },
    );
    expect(m.codecs).toEqual({ video: "hevc", audio: "eac3" });
  });
});

describe("playing without the graphics card", () => {
  afterEach(() => void delete (globalThis as { __TOMADA_WITHOUT_CARD__?: boolean }).__TOMADA_WITHOUT_CARD__);
  const none = () => "";

  it("says how a phone's HEVC plays again, and only of what the card would decode", () => {
    expect(codecVerdict({ video: "hevc" }, "video", none)!.fix).toMatch(/^Convert it/);
    (globalThis as { __TOMADA_WITHOUT_CARD__?: boolean }).__TOMADA_WITHOUT_CARD__ = true;
    expect(codecVerdict({ video: "hevc" }, "video", none)!.fix).toMatch(/^Turn off “Play video without the graphics card”/);
    expect(codecVerdict({ video: "prores" }, "video", none)!.fix).toMatch(/^Convert it/);
  });

  it("forgets what it found once the card is used again", () => {
    const with_ = mediaStackVersion();
    (globalThis as { __TOMADA_WITHOUT_CARD__?: boolean }).__TOMADA_WITHOUT_CARD__ = true;
    expect(mediaStackVersion()).not.toBe(with_);
  });
});

describe("verdicts", () => {
  it("1. up front: names the codec this computer can't decode, and leaves unknown ones alone", () => {
    expect(codecVerdict({ video: "hevc", audio: "aac" }, "video", webview2)).toMatchObject({ part: "picture", reason: expect.stringContaining("HEVC (H.265) video") });
    expect(codecVerdict({ video: "h264", audio: "eac3" }, "video", webview2)).toMatchObject({ part: "sound", reason: expect.stringContaining("E-AC-3") });
    expect(codecVerdict({ video: "hevc", audio: "eac3" }, "video", webview2)?.part).toBe("file");
    expect(codecVerdict({ video: "h264", audio: "dts" }, "video", webview2)?.part).toBe("sound"); // no browser plays DTS
    expect(codecVerdict({ video: "h264", audio: "aac" }, "video", webview2)).toBeNull();
    expect(codecVerdict({ video: "something-new" }, "video", webview2)).toBeNull();
    expect(codecVerdict(undefined, "video", webview2)).toBeNull();
    expect(codecVerdict({ video: "hevc", audio: "eac3" }, "video", webview2)?.fix).toMatch(/Convert it to MP4 \(H\.264 video, AAC sound\)/);
  });

  it("2a. element errors: decode and unsupported count, network ones don't", () => {
    expect(errorVerdict(4, "picture")?.part).toBe("file");
    expect(errorVerdict(3, "picture")?.part).toBe("file");
    expect(errorVerdict(4, "sound")?.part).toBe("sound");
    expect(errorVerdict(2, "picture")).toBeNull();
    expect(errorVerdict(undefined, "picture")).toBeNull();
  });

  it("2b. metadata with no picture size on a video", () => {
    expect(metadataVerdict({ videoWidth: 0, videoHeight: 0 }, video())?.part).toBe("picture");
    expect(metadataVerdict({ videoWidth: 1920, videoHeight: 1080 }, video())).toBeNull();
    expect(metadataVerdict({ videoWidth: 0, videoHeight: 0 }, video({ kind: "audio" }))).toBeNull();
  });

  it("3. playback that runs without decoding", () => {
    const ok = { played: 3, advanced: 3, videoBytes: 1000, audioBytes: 1000 };
    expect(playVerdict(ok, "picture", video())).toBeNull();
    expect(playVerdict({ ...ok, played: 1, advanced: 0 }, "picture", video())).toBeNull(); // too early to judge
    expect(playVerdict({ ...ok, advanced: 0 }, "picture", video())?.part).toBe("file");
    expect(playVerdict({ ...ok, advanced: 0 }, "sound", video({ kind: "audio" }))?.part).toBe("sound");
    expect(playVerdict({ ...ok, videoBytes: 0 }, "picture", video())?.part).toBe("picture");
    expect(playVerdict({ ...ok, audioBytes: 0 }, "picture", video())?.part).toBe("sound");
    expect(playVerdict({ ...ok, audioBytes: 0 }, "picture", video({ hasAudio: false }))).toBeNull();
    expect(playVerdict({ played: 3, advanced: 3 }, "picture", video())).toBeNull(); // no byte counters outside Chromium
  });
});

describe("memory", () => {
  it("remembers a finding per media item, engine media across reloads, and combines picture and sound into the whole file", () => {
    const a = video({ id: "ab".repeat(32) });
    expect(unplayableOf(a, webview2)).toBeNull();
    reportUnplayable(a, playVerdict({ played: 3, advanced: 3, audioBytes: 0, videoBytes: 1 }, "picture", a)!);
    expect(unplayableOf(a)?.part).toBe("sound");
    expect(JSON.parse(localStorage.getItem("tomada.unplayable.v2")!).items).toHaveProperty("ab".repeat(32));
    reportUnplayable(video({ id: "m-demo" }), errorVerdict(4, "picture")!);
    expect(JSON.parse(localStorage.getItem("tomada.unplayable.v2")!).items).not.toHaveProperty("m-demo");
    reportUnplayable(a, metadataVerdict({ videoWidth: 0, videoHeight: 0 }, a)!);
    expect(unplayableOf(a)?.part).toBe("file");
    expect(unplayableOf(video({ id: "m2" }), webview2)).toBeNull();
  });

  it("prefers a remembered finding to the codec check", () => {
    const a = video({ codecs: { video: "h264", audio: "aac" } });
    expect(unplayableOf(a, webview2)).toBeNull();
    reportUnplayable(a, errorVerdict(4, "picture")!);
    expect(unplayableOf(a, webview2)?.reason).toBe("This computer can’t decode this file.");
  });

  it("says it with the codec's name when the codec check covers what playback found", () => {
    const a = video({ codecs: { video: "hevc", audio: "aac" } });
    reportUnplayable(a, metadataVerdict({ videoWidth: 0, videoHeight: 0 }, a)!);
    expect(unplayableOf(a, webview2)?.reason).toMatch(/HEVC \(H\.265\) video/);
  });
});
