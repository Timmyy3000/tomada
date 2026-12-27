import { expect, it, vi } from "vitest";
import { versionId } from "../../../domain/versions";
import { EngineClient, ENGINE_CONTRACT } from "../engineClient";
import type { EngineBranch, EngineClip } from "../wire";
import { FakeTransport, initResult, toolResult } from "./fakeTransport";

const M = "a".repeat(64);
const clip = (id: string, start: string): EngineClip => ({ id, media: M, stream: "video", track: 0, start, source_in: "0", duration: "1" });
const FILM = "p.toma";
const SHORT = versionId(FILM, "short");

/** An engine whose film has main at step 4 and "short" at step 6, and a clip of its own in each. */
async function engine() {
  const t = new FakeTransport();
  const calls: [string, Record<string, unknown>][] = [];
  const tips: Record<string, number> = { main: 4, short: 6 };
  const titles: Record<string, string | undefined> = { short: "Shorter" };
  const branches = (): EngineBranch[] => Object.entries(tips).map(([name, tip]) => ({ name, tip, origin: 1, can_undo: true, can_redo: false, ...(titles[name] ? { title: titles[name]! } : {}), changed: { at: "2026-12-27T10:00:00Z", author: name === "main" ? "tomada-desktop" : "codex", label: `Edit of ${name}` } }));
  t.responder = (msg) => {
    if (msg.method === "initialize") return initResult(msg.id!);
    const name = msg.params?.name as string;
    const args = (msg.params?.arguments ?? {}) as Record<string, unknown>;
    calls.push([name, args]);
    const at = (args.branch as string | undefined) ?? "main";
    if (name === "project_status") {
      if (!(at in tips)) return toolResult(msg.id!, { error: { code: "not_found", message: `no branch "${at}"` } }, true);
      return toolResult(msg.id!, { contract: ENGINE_CONTRACT, revision: tips[at], head_revision: tips[at], state_hash: `${at}${tips[at]}`, state: { canvas: { width: 1920, height: 1080 }, timeline: { frame_rate: "30", audio_rate: 48000, clips: [clip(`of-${at}`, "0")] } }, media: [], branches: branches() });
    }
    if (name === "edit_apply") return toolResult(msg.id!, { revision: (tips[at] = Math.max(...Object.values(tips)) + 1), parent: args.expected_revision, state_hash: "x", retried: false });
    if (name === "edit_undo") return toolResult(msg.id!, { revision: (tips[at] = Math.max(...Object.values(tips)) + 1), undone_revision: args.expected_revision, state_hash: "x" });
    if (name === "project_watch") return toolResult(msg.id!, { project: FILM, branch: at, revision: tips[at] });
    if (name === "branch_create") return toolResult(msg.id!, { name: args.name, tip: (tips[args.name as string] = args.revision as number), origin: args.revision, state_hash: "x", can_undo: false, can_redo: false });
    if (name === "history_list") return undefined;
    return toolResult(msg.id!, {});
  };
  const client = new EngineClient(t, "/ws");
  await client.openProject(FILM);
  client.showing(FILM);
  await client.openProject(SHORT);
  const of = (name: string) => calls.filter(([n]) => n === name).map(([, a]) => a);
  const notice = (method: string, params: object) => t.emit({ jsonrpc: "2.0", method: `notifications/tomada/${method}`, params: { project: FILM, ...params } });
  return { t, client, calls, of, tips, notice };
}
const settle = () => new Promise((r) => setTimeout(r, 0));

it("reads and edits each version by its own name and head, however they take turns", async () => {
  const { client, of } = await engine();
  const film = await client.openProject(FILM);
  const short = await client.openProject(SHORT);
  expect([film.id, short.id, film.path, short.path]).toEqual([FILM, SHORT, "/ws/p.toma", "/ws/p.toma"]);
  expect([film, short].map((p) => p.sequence.clips[0]!.id)).toEqual(["of-main", "of-short"]);
  // Asked for at once, as when one switches while an edit is on its way.
  await Promise.all([client.applyEdit(SHORT, { type: "move", clipIds: ["of-short"], delta: 30 }), client.applyEdit(FILM, { type: "move", clipIds: ["of-main"], delta: 30 })]);
  expect(of("edit_apply").map((a) => [a.project, a.branch, a.expected_revision])).toEqual([[FILM, "short", 6], [FILM, undefined, 4]]);
  await client.undo(SHORT);
  expect(of("edit_undo").at(-1)).toMatchObject({ project: FILM, branch: "short", expected_revision: 7 });
});

it("lists the versions with who changed each last, and makes one from the step that is shown", async () => {
  const { client, of } = await engine();
  expect(client.versions(FILM)).toEqual([
    { name: "main", title: "Main version", tip: 4, origin: 1, at: Date.parse("2026-12-27T10:00:00Z"), author: "tomada-desktop", label: "Edit of main" },
    { name: "short", title: "Shorter", tip: 6, origin: 1, at: Date.parse("2026-12-27T10:00:00Z"), author: "codex", label: "Edit of short" },
  ]);
  const id = await client.createVersion(SHORT, "Für später");
  expect(id).toBe(versionId(FILM, "fur-spater"));
  expect(of("branch_create")).toEqual([{ project: FILM, name: "fur-spater", revision: 6, title: "Für später" }]);
  expect(client.versions(FILM).at(-1)).toMatchObject({ name: "fur-spater", title: "Für später", tip: 6 });
});

it("watches the version that is shown, hears of the others, and doesn't end the new watch with the old one", async () => {
  const { client, of, notice } = await engine();
  const [onFilm, onShort, news] = [vi.fn(), vi.fn(), vi.fn()];
  const stop = client.watchChanges(FILM, onFilm, () => {});
  await settle();
  stop();
  client.watchChanges(SHORT, onShort, () => {});
  client.watchVersions(SHORT, news);
  await settle();
  expect(of("project_watch").map((a) => [a.branch, a.branches])).toEqual([[undefined, true], ["short", true]]);
  expect(of("project_unwatch")).toEqual([]);
  const moved = (branch: string, revision: number) => notice("revision", { branch, revision, state_hash: "y", previous_revision: revision - 1, can_undo: true, can_redo: false, author: "codex", own: false });
  // One of main that was on its way when the watch moved: not this version's.
  moved("main", 9);
  expect(onShort).not.toHaveBeenCalled();
  expect(await client.changedElsewhere(SHORT)).toBe(false);
  moved("short", 10);
  expect(onShort).toHaveBeenCalledTimes(1);
  expect(onFilm).not.toHaveBeenCalled();

  notice("branches", { name: "main", tip: 11, author: "codex", own: false });
  expect(news).toHaveBeenLastCalledWith(expect.objectContaining({ what: "changed", own: false, author: "codex", version: expect.objectContaining({ name: "main", tip: 11, author: "codex" }) }));
  expect(news.mock.lastCall![0].version.at).toBeGreaterThan(Date.now() - 5000);
  notice("branches", { name: "try", title: "A try", tip: 11, origin: 11, author: "codex", own: false });
  expect(news).toHaveBeenLastCalledWith(expect.objectContaining({ what: "made", version: expect.objectContaining({ title: "A try" }) }));
  notice("branches", { name: "try", title: "Another", tip: 11, own: true });
  expect(news).toHaveBeenLastCalledWith(expect.objectContaining({ what: "renamed", own: true }));
  expect(client.versions(FILM).map((v) => v.title)).toEqual(["Main version", "Shorter", "Another"]);
});

it("has the film once on Home, whichever version was open", async () => {
  const { client } = await engine();
  expect((await client.listRecents()).map((r) => r.id)).toEqual([FILM]);
});
