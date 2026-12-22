import { ENGINE_CONTRACT } from "../engineClient";
import type { Sequence } from "../../../domain/types";
import { EngineClient } from "../engineClient";
import type { EngineClip, EngineStatus, TimelineDiff } from "../wire";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

/*
 * 22H: the settings this client holds for a track (its colour) go with the track when it moves, whoever moved
 * it, by whichever path the new timeline arrives.
 */
const M = "a".repeat(64);
const sound = (id: string, track: number): EngineClip => ({ id, media: M, stream: "audio", track, start: "0", source_in: "0", duration: "1" });
/** Each clip's track after move_track from `from` to `to`, as the engine renumbers. */
const moved = (clips: EngineClip[], from: number, to: number) =>
  clips.map((c) => {
    const k = c.track;
    const track = k === from ? to : from < to && k > from && k <= to ? k - 1 : from > to && k >= to && k < from ? k + 1 : k;
    return { ...c, track };
  });

/** An engine at head 1 with sound on the given tracks; edits, undo and redo move between the states the test sets. */
function engine(clips: EngineClip[]) {
  const t = new FakeTransport();
  let head = 1;
  let now = clips;
  /** The timeline each own commit made, and the one before it. */
  const commits = new Map<number, { before: EngineClip[]; after: EngineClip[] }>();
  /** What the next undo returns: the revision it undoes and the timeline after. */
  const next = { undone: 0, redone: 0, diff: undefined as TimelineDiff | undefined };
  const status = (): EngineStatus => ({
    contract: ENGINE_CONTRACT,
    revision: head,
    head_revision: head,
    state_hash: String(head),
    state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: now } },
    media: [{ hash: M, name: "a.wav", path: "media/a.wav", bytes: 1, audio: { sample_rate: 48000, channels: 2, samples: 480000, start: "0", end: "10", codec: "pcm_s16le" } }],
    branches: [{ name: "main", tip: head, can_undo: true, can_redo: true }],
  });
  t.responder = (msg) => {
    if (msg.method === "initialize") return initResult(msg.id!);
    const name = msg.params?.name as string;
    const args = (msg.params?.arguments ?? {}) as { ops?: { op: string; from: number; to: number }[] };
    if (name === "project_status") return toolResult(msg.id!, status());
    if (name === "edit_apply") {
      const op = args.ops![0]!;
      const before = now;
      now = moved(now, op.from, op.to);
      commits.set(++head, { before, after: now });
      return toolResult(msg.id!, { revision: head, parent: head - 1, state_hash: String(head), retried: false });
    }
    if (name === "edit_undo") {
      now = commits.get(next.undone)?.before ?? now;
      return toolResult(msg.id!, { revision: ++head, undone_revision: next.undone, state_hash: String(head) });
    }
    if (name === "edit_redo") {
      now = commits.get(next.redone)!.after;
      return toolResult(msg.id!, { revision: ++head, redone_revision: next.redone, state_hash: String(head) });
    }
    if (name === "project_watch") return toolResult(msg.id!, { project: "p.toma", branch: "main", revision: head });
    if (name === "timeline_diff") return toolResult(msg.id!, next.diff!);
    return undefined;
  };
  return {
    t,
    next,
    /** An agent's change: the engine's timeline becomes `clips` at a new head, unknown to this client. */
    agent(clips: EngineClip[]) {
      now = clips;
      head++;
    },
    revision: (revision: number) =>
      t.emit({
        jsonrpc: "2.0",
        method: "notifications/tomada/revision",
        params: { project: "p.toma", branch: "main", revision, state_hash: String(revision), previous_revision: revision - 1, can_undo: true, can_redo: false, undo_label: "Agent's", redo_label: null, author: "an agent", own: false },
      }),
  };
}

const coloured = (seq: Sequence) => seq.tracks.filter((t) => t.color).map((t) => t.id);

async function opened(clips: EngineClip[]) {
  const e = engine(clips);
  const client = new EngineClient(e.t, "/ws");
  await client.openProject("p.toma");
  await client.applyEdit("p.toma", { type: "track", trackId: "A3", patch: { color: "rose" } });
  return { ...e, client };
}

describe("held track settings follow track moves", () => {
  it("a move across an empty track takes its colour along, and undo and redo bring it back exactly", async () => {
    // A1 and A3 hold sound, A2 is empty, A3 has a colour. A3 goes to the top.
    const { client, next } = await opened([sound("one", 0), sound("three", 2)]);
    const r = await client.applyEdit("p.toma", { type: "moveTrack", trackId: "A3", to: "A1" });
    expect(r.sequence.clips.find((c) => c.id === "three")?.trackId).toBe("A1");
    expect(coloured(r.sequence)).toEqual(["A1"]);
    next.undone = 2;
    expect(coloured((await client.undo("p.toma"))!.sequence)).toEqual(["A3"]);
    next.redone = 2;
    expect(coloured((await client.redo("p.toma"))!.sequence)).toEqual(["A1"]);
  });

  it("an agent's move read back with project_status takes the colour to the track's new id", async () => {
    const { client, agent, next } = await opened([sound("one", 0), sound("two", 1), sound("three", 2)]);
    await client.applyEdit("p.toma", { type: "track", trackId: "A1", patch: { muted: true } });
    // The agent moved A3 to the top; this client's undo then reads the project (it undoes a revision it didn't make).
    agent([sound("three", 0), sound("one", 1), sound("two", 2)]);
    next.undone = 99;
    expect(coloured((await client.undo("p.toma"))!.sequence)).toEqual(["A1"]);
  });

  it("an agent's move that arrives as a timeline_diff takes the colour to the track's new id", async () => {
    const { client, next, revision } = await opened([sound("one", 0), sound("two", 1), sound("three", 2)]);
    client.watchChanges("p.toma", () => {}, () => {});
    await new Promise((r) => setTimeout(r, 0));
    next.diff = {
      from: 2,
      to: 3,
      state_hash: "3",
      clips: { added: [], changed: [sound("three", 0), sound("one", 1), sound("two", 2)], removed: [] },
      audio_tracks: { changed: [], removed: [] },
      tracks: {},
      sections: [],
    };
    revision(3);
    expect(coloured((await client.openProject("p.toma")).sequence)).toEqual(["A1"]);
  });
});
