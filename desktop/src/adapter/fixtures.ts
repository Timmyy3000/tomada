import { DEFAULT_FRAME, DEFAULT_TEXT } from "../domain/properties";
import type { ProviderEvent } from "../../agent-host/events";
import type { AgentConnection, MediaAsset, Project, RecentProject } from "../domain/types";

/**
 * Deterministic demo data. Media files are generated locally by
 * `bun run fixtures:media` (original synthetic footage, not committed).
 */
export const FPS = 30;
const s = (sec: number) => Math.round(sec * FPS);
const BASE_TIME = Date.UTC(2026, 11, 20, 14, 32);

export const DEMO_MEDIA_DIR = "/demo";

function asset(id: string, name: string, file: string, seconds: number, extra: Partial<MediaAsset> = {}): MediaAsset {
  return {
    id,
    name,
    kind: "video",
    duration: s(seconds),
    width: 1280,
    height: 720,
    hasAudio: true,
    url: `${DEMO_MEDIA_DIR}/${file}.mp4`,
    thumbnailUrl: `${DEMO_MEDIA_DIR}/${file}.jpg`,
    status: "ready",
    addedAt: BASE_TIME,
    ...extra,
  };
}

export function demoProject(): Project {
  const media: MediaAsset[] = [
    asset("m-street", "street.mov", "street", 8),
    asset("m-interview", "interview-b.mp4", "interview", 72),
    asset("m-product", "product.mp4", "product", 8, { hasAudio: false }),
    asset("m-beach", "beach-01.mov", "beach", 20),
    asset("m-harbor", "harbor.mp4", "harbor", 12),
    {
      id: "m-music",
      name: "warm-loop.m4a",
      kind: "audio",
      duration: s(30),
      hasAudio: true,
      url: `${DEMO_MEDIA_DIR}/music.m4a`,
      status: "ready",
      addedAt: BASE_TIME,
      folderId: "f-sound",
    },
    {
      id: "m-still",
      name: "product-still.jpg",
      kind: "image",
      duration: s(5),
      width: 1280,
      height: 720,
      hasAudio: false,
      url: `${DEMO_MEDIA_DIR}/product.jpg`,
      thumbnailUrl: `${DEMO_MEDIA_DIR}/product.jpg`,
      status: "ready",
      addedAt: BASE_TIME,
    },
  ];
  return {
    id: "p-walkthrough",
    name: "First walkthrough",
    path: "~/Tomada/First walkthrough.toma",
    modifiedAt: BASE_TIME,
    media,
    folders: [{ id: "f-sound", name: "Sound" }],
    sequence: {
      fps: FPS,
      frame: { ...DEFAULT_FRAME },
      tracks: [
        { id: "t-v2", ref: "V2", role: "overlay", initialRole: "overlay", hidden: false, muted: false, locked: false, soloed: false, color: null },
        { id: "t-v1", ref: "V1", role: "video", initialRole: "video", hidden: false, muted: false, locked: false, soloed: false, color: null },
        { id: "t-a1", ref: "A1", role: "audio", initialRole: "audio", hidden: false, muted: false, locked: false, soloed: false, color: null },
        { id: "t-a2", ref: "A2", role: "music", initialRole: "music", hidden: false, muted: false, locked: false, soloed: false, color: null },
      ],
      clips: [
        { id: "c-street", trackId: "t-v1", assetId: "m-street", start: 0, sourceIn: 0, duration: s(6) },
        { id: "c-interview", trackId: "t-v1", assetId: "m-interview", start: s(6), sourceIn: s(10), duration: s(18), linkId: "l-int" },
        {
          id: "c-interview-a",
          trackId: "t-a1",
          assetId: "m-interview",
          start: s(6),
          sourceIn: s(10),
          duration: s(18),
          linkId: "l-int",
          sound: { fadeIn: 15, fadeOut: 30, duck: { on: true, depthDb: -12 } },
        },
        { id: "c-beach", trackId: "t-v1", assetId: "m-beach", start: s(24), sourceIn: s(2), duration: s(8) },
        // A small picture over the interview, right of centre.
        { id: "c-product", trackId: "t-v2", assetId: "m-product", start: s(12), sourceIn: 0, duration: s(8), transform: { x: 520, scale: 38 } },
        {
          id: "c-title",
          trackId: "t-v2",
          assetId: "",
          start: 0,
          sourceIn: 0,
          duration: s(4),
          text: { ...DEFAULT_TEXT, words: "Meet the walkthrough" },
        },
        { id: "c-still", trackId: "t-v2", assetId: "m-still", start: s(26), sourceIn: 0, duration: s(4), framing: "fill" },
        { id: "c-music", trackId: "t-a2", assetId: "m-music", start: 0, sourceIn: 0, duration: s(30), sound: { volumeDb: -8 } },
      ],
    },
  };
}

export function demoRecents(): RecentProject[] {
  return [
    {
      id: "p-walkthrough",
      name: "First walkthrough",
      folder: "~/Tomada",
      path: "~/Tomada/First walkthrough.toma",
      modifiedAt: BASE_TIME,
      openedAt: BASE_TIME,
      duration: s(32),
      fps: FPS,
      thumbnailUrl: `${DEMO_MEDIA_DIR}/interview.jpg`,
      missing: false,
    },
    {
      id: "p-launch",
      name: "Launch teaser",
      folder: "~/Tomada",
      path: "~/Tomada/Launch teaser.toma",
      modifiedAt: BASE_TIME - 86_400_000,
      openedAt: BASE_TIME - 86_400_000,
      duration: s(45),
      fps: FPS,
      thumbnailUrl: `${DEMO_MEDIA_DIR}/beach.jpg`,
      missing: false,
    },
    {
      id: "p-harbor",
      name: "Harbor recap",
      folder: "~/Videos/Client",
      path: "~/Videos/Client/Harbor recap.toma",
      modifiedAt: BASE_TIME - 4 * 86_400_000,
      openedAt: BASE_TIME - 3 * 86_400_000,
      duration: s(78),
      fps: FPS,
      thumbnailUrl: `${DEMO_MEDIA_DIR}/harbor.jpg`,
      missing: true,
    },
  ];
}

/** A scripted agent turn for the Agent panel's screenshots and tests: a read, a question, an edit that lands. */
export function demoAgentTurn(): ProviderEvent[] {
  const turnId = "demo-turn";
  return [
    { type: "turn.started", turnId },
    { type: "text.delta", turnId, text: "Moving the screen recording to 00:12." },
    { type: "tool.started", turnId, toolId: "s1", name: "timeline_inspect", server: "tomada" },
    { type: "tool.finished", turnId, toolId: "s1", ok: true },
    { type: "approval.needed", turnId, approvalId: "a1", title: "Read a file outside the workspace", detail: "C:/Users/me/Desktop/launch-script.txt" },
    { type: "tool.started", turnId, toolId: "s2", name: "edit_apply", server: "tomada" },
    { type: "tool.finished", turnId, toolId: "s2", ok: true },
    { type: "edit.landed", turnId, toolId: "s2", tool: "edit_apply", revision: 2 },
    { type: "text.delta", turnId, text: "Moved the demo 4 seconds earlier. Captions and music are unchanged." },
    { type: "turn.done", turnId, status: "completed" },
  ];
}

/** A local catalog so the picker can be explored. Nothing is sent to a model. */
export function demoAgent(): AgentConnection {
  return {
    status: "demo",
    providerLabel: "Demo catalog",
    models: [
      { id: "claude-opus", label: "Claude Opus", provider: "Claude Code", efforts: ["Low", "Medium", "High"], defaultEffort: "High" },
      { id: "claude-sonnet", label: "Claude Sonnet", provider: "Claude Code", efforts: ["Low", "Medium", "High"], defaultEffort: "Medium" },
      { id: "codex", label: "GPT Codex", provider: "Codex", efforts: ["Low", "Medium", "High"], defaultEffort: "Medium" },
      { id: "fast", label: "Fast local model", provider: "Codex", efforts: [] },
    ],
  };
}
