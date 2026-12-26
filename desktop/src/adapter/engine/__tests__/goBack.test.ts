import { expect, it } from "vitest";
import { createEditorStore } from "../../../state/store";
import { ENGINE_CONTRACT, EngineClient } from "../engineClient";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

/* Undo, Redo, going back and "Bring back what you undid" together, on a small engine with a real history: clips that move by so much. */

type Starts = Record<string, number>;
interface Rev {
  revision: number;
  parent: number | null;
  kind: "create" | "edit" | "undo" | "redo";
  undoes?: number;
  redoes?: number;
  /** Undone in one call with the one before. */
  together?: true;
  label?: string;
  batch_id?: string;
  ops: Record<string, unknown>[];
  state: Starts;
}
const M = "a".repeat(64);

function engine() {
  const t = new FakeTransport();
  const revs: Rev[] = [{ revision: 0, parent: null, kind: "create", ops: [], state: { a: 0, b: 300, c: 600, d: 900 } }];
  const head = () => revs.at(-1)!;
  const add = (r: Omit<Rev, "revision" | "parent">) => {
    revs.push({ revision: revs.length, parent: head().revision, ...r });
    return head();
  };
  /** What a next undo takes back, and what a next redo answers. */
  const undoable = () => {
    const gone = new Set<number>();
    for (const r of [...revs].reverse()) {
      if (r.kind === "undo") gone.add(r.undoes!);
      else if (r.kind === "redo") gone.delete(revs[r.redoes!]!.undoes!);
      if ((r.kind === "edit" || r.kind === "redo") && !gone.has(r.revision)) return r;
    }
    return undefined;
  };
  const redoable = () => {
    const answered = new Set<number>();
    for (const r of [...revs].reverse()) {
      if (r.kind === "redo") answered.add(r.redoes!);
      else if (r.kind !== "undo") return undefined;
      else if (!answered.has(r.revision)) return r;
    }
    return undefined;
  };
  const refuse = (code: string, message = code) => ({ error: { code, message } });
  const answer = (name: string, args: Record<string, unknown>): object | undefined => {
    if (name === "project_status") {
      const clips = Object.entries(head().state).map(([id, start]) => ({ id, media: M, stream: "video", track: 0, start: `${start}/30`, source_in: "0", duration: "1" }));
      return {
        contract: ENGINE_CONTRACT,
        revision: head().revision,
        head_revision: head().revision,
        state_hash: JSON.stringify(head().state),
        state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips } },
        media: [{ hash: M, name: "a.mp4", path: "media/a.mp4", bytes: 1, video: { width: 320, height: 240, frame_rate: "30", frames: 300, start: "0", end: "10", codec: "h264" } }],
        branches: [{ name: "main", tip: head().revision, can_undo: !!undoable(), can_redo: !!redoable() }],
      };
    }
    if (name === "history_list") return { revisions: revs.map(({ state, ...r }) => ({ ...r, author: "tomada-desktop", state_hash: JSON.stringify(state) })) };
    if (name === "edit_apply") {
      const ops = args.ops as { op: string; id: string; delta_frames: number }[];
      const state = { ...head().state };
      for (const o of ops) state[o.id] = state[o.id]! + o.delta_frames;
      const r = add({ kind: "edit", ops, label: args.label as string, batch_id: args.batch_id as string, state });
      return { revision: r.revision, parent: r.parent, state_hash: JSON.stringify(state), retried: false };
    }
    if (name === "edit_undo" && args.to !== undefined) {
      const to = revs[args.to as number]!;
      if (JSON.stringify(to.state) === JSON.stringify(head().state)) return refuse("invalid_op", "going back changes nothing");
      const r = add({ kind: "edit", ops: [{ op: "restore_state", revision: to.revision }], batch_id: args.batch_id as string, state: to.state });
      return { revision: r.revision, restored_revision: to.revision, state_hash: JSON.stringify(r.state) };
    }
    if (name === "edit_undo") {
      const of = undoable();
      if (!of) return refuse("nothing_to_undo");
      const r = add({ kind: "undo", undoes: of.revision, ops: [], state: revs[of.parent!]!.state });
      return { revision: r.revision, undone_revision: of.revision, state_hash: JSON.stringify(r.state) };
    }
    if (name === "edit_redo") {
      const of = redoable();
      if (!of) return refuse("nothing_to_redo");
      const redone: { revision: number; label?: string | undefined }[] = [];
      for (let next: Rev | undefined = of; next; next = next.together && redoable()) {
        const edit = revs[next.undoes!]!;
        add({ kind: "redo", redoes: next.revision, ops: edit.ops, state: edit.state });
        redone.push({ revision: edit.revision, label: edit.label });
      }
      return { revision: head().revision, redone_revision: redone.at(-1)!.revision, state_hash: JSON.stringify(head().state), ...(redone.length > 1 ? { redone } : {}) };
    }
    return undefined;
  };
  t.responder = (msg) => {
    if (msg.method === "initialize") return initResult(msg.id!);
    const out = answer(msg.params?.name as string, (msg.params?.arguments ?? {}) as Record<string, unknown>);
    return out && toolResult(msg.id!, out, "error" in out);
  };
  /** An agent takes back the last `n` edits in one call. */
  const undoAll = (n: number) => {
    for (let i = 0; i < n; i++) {
      const of = undoable()!;
      add({ kind: "undo", undoes: of.revision, ops: [], state: revs[of.parent!]!.state, ...(i ? { together: true as const } : {}) });
    }
  };
  return { t, revs, head, undoAll };
}

async function opened() {
  const { t, revs, head, undoAll } = engine();
  const client = new EngineClient(t, "/ws", { mediaPresent: async () => true });
  const store = createEditorStore(client);
  const s = () => store.getState();
  await s().openProject("p.toma");
  /** Moves a clip by so many frames: made again on top of itself, it would go twice as far. */
  const move = async (id: string, delta = 30) => {
    expect(await s().edit({ type: "move", clipIds: [id], delta }, `Moved ${id}`, `Move ${id}`)).toBe(true);
    return head().revision;
  };
  /** How far each has moved. */
  const moved = () => {
    const now = Object.fromEntries(s().project!.sequence.clips.map((c) => [c.id, c.start]));
    expect(now).toEqual(head().state);
    return [now.a!, now.b! - 300, now.c! - 600, now.d! - 900];
  };
  return { s, move, moved, revs, head, undoAll, client };
}

it("brings back the very step asked for, not the one Redo would make again", async () => {
  const { s, move, moved, head } = await opened();
  const a = await move("a");
  await s().undo();
  const b = await move("b");
  await s().undo();
  expect(await s().goTo(a, "“Moved a”")).toBe(true);
  expect(moved()).toEqual([30, 0, 0, 0]);
  expect(head().kind).toBe("edit");
  // The newest one undone, also through a redo, is one Redo away: no step of its own.
  await s().undo();
  await s().goTo(b, "“Moved b”");
  expect(moved()).toEqual([0, 30, 0, 0]);
  const c = await move("c");
  await s().undo();
  await s().redo();
  await s().undo();
  expect(await s().goTo(c, "“Moved c”")).toBe(true);
  expect([head().kind, moved()]).toEqual(["redo", [0, 30, 30, 0]]);
});

it("makes a whole request again with one Redo, and takes it back edit by edit", async () => {
  const { s, move, moved, undoAll, client } = await opened();
  // As the app does while it is open: a refresh then is no new opening, where Undo would stop.
  client.showing("p.toma");
  await move("a");
  await move("b");
  await move("c");
  undoAll(2);
  await s().syncExternal();
  expect(moved()).toEqual([30, 0, 0, 0]);
  await s().redo();
  expect(moved()).toEqual([30, 30, 30, 0]);
  expect(s().canRedo).toBe(false);
  await s().undo();
  expect(moved()).toEqual([30, 30, 0, 0]);
  await s().undo();
  await s().undo();
  expect(moved()).toEqual([0, 0, 0, 0]);
  await s().redo();
  expect(moved()).toEqual([30, 0, 0, 0]);
});

it("goes to the first edit of a request taken back as one, not to all of it", async () => {
  const { s, move, moved, undoAll, client } = await opened();
  client.showing("p.toma");
  const a = await move("a");
  await move("b");
  await move("c");
  undoAll(3);
  await s().syncExternal();
  expect(moved()).toEqual([0, 0, 0, 0]);
  expect(await s().goTo(a, "“Moved a”")).toBe(true);
  expect(moved()).toEqual([30, 0, 0, 0]);
});

it("offers to bring back only what leaves the new edit in the film, and says what else it did when asked", async () => {
  const { s, move, moved } = await opened();
  await move("a");
  await s().undo();
  await move("b");
  // An edit undone, and one made since: it stays, as the button says.
  expect(s().toast).toMatchObject({ offer: "bringBack" });
  const b = await s().bringBack(true);
  expect([b, moved(), s().toast?.text]).toEqual([true, [30, 30, 0, 0], "Brought back “Move a”"]);

  // Back to the start, undone, and a new edit: bringing that back takes the new one out.
  await s().goTo(0, "the start");
  await s().undo();
  await move("d");
  expect(s().toast?.offer).toBeUndefined();
  expect(await s().bringBack(true)).toBe(false);
  expect(moved()).toEqual([30, 30, 0, 30]);
  expect(await s().bringBack()).toBe(true);
  expect(moved()).toEqual([0, 0, 0, 0]);
  expect(s().toast).toMatchObject({ text: "Went back to the start. Later edits were taken out.", undoable: true });
  await s().undo();
  expect(moved()).toEqual([30, 30, 0, 30]);
});

it("says that going back and what was done after it are two steps", async () => {
  const { s, move, moved } = await opened();
  const a = await move("a");
  await move("b");
  await s().goTo(a, "“Moved a”");
  await move("c");
  await s().undo();
  await s().undo();
  await move("d");
  expect(moved()).toEqual([30, 30, 0, 30]);
  expect(await s().bringBack()).toBe(true);
  expect(moved()).toEqual([30, 0, 30, 0]);
  expect(s().toast?.text).toBe("Went back to “Moved a”, then brought back 1 edit. Later edits were taken out. It takes two Undos to take this back.");
  await s().undo();
  await s().undo();
  expect(moved()).toEqual([30, 30, 0, 30]);
});

it("never makes again what going back to a step has brought back already", async () => {
  const { s, move, moved, revs } = await opened();
  await move("a");
  const b = await move("b");
  await s().undo();
  await s().undo();
  await s().goTo(b, "“Moved b”");
  expect(moved()).toEqual([30, 30, 0, 0]);
  const steps = revs.length;
  expect(await s().bringBack()).toBe(false);
  expect(s().toast?.text).toBe("There’s nothing undone left to bring back.");
  expect([moved(), revs.length]).toEqual([[30, 30, 0, 0], steps]);
});
