import { describe, expect, it } from "vitest";
import { difference, inFilm, inWords, linesOf, PERSON, requestsOf, rowName, whoName, whoOf, type HistoryRow } from "../history";

const MIN = 60_000;
const row = (id: number, more: Partial<HistoryRow> = {}): HistoryRow => ({ id, parent: id - 1, kind: "edit", author: PERSON, at: id * MIN, label: `Move ${id}`, ...more });
const made: HistoryRow = { id: 0, kind: "create", at: 0 };
const undo = (id: number, of: number) => row(id, { kind: "undo", of });
const redo = (id: number, of: number) => row(id, { kind: "redo", of });
const back = (id: number, of: number) => row(id, { of, label: undefined as unknown as string });
const map = (rows: HistoryRow[]) => new Map(rows.map((r) => [r.id, r]));
const film = (rows: HistoryRow[], from = rows.at(-1)!.id) => [...inFilm(map(rows), from).edits].sort((a, b) => a - b);

describe("what is in the film", () => {
  it("follows undo, redo and going back, in any order", () => {
    const rows = [made, row(1), row(2), row(3)];
    expect(film(rows)).toEqual([1, 2, 3]);
    rows.push(undo(4, 3), undo(5, 2));
    expect(film(rows)).toEqual([1]);
    rows.push(redo(6, 5));
    expect(film(rows)).toEqual([1, 2]);
    // Another edit after an undo: what was undone stays out.
    rows.push(row(7));
    expect(film(rows)).toEqual([1, 2, 7]);
    rows.push(back(8, 1));
    expect(film(rows)).toEqual([1, 8]);
    rows.push(undo(9, 8));
    expect(film(rows)).toEqual([1, 2, 7]);
    // To something undone: as it was then, without what came after.
    rows.push(back(10, 3));
    expect(film(rows)).toEqual([1, 2, 3, 10]);
    rows.push(back(11, 0));
    expect(film(rows)).toEqual([11]);
  });

  it("says where the steps it knows end", () => {
    expect(inFilm(map([row(5), row(6)]), 6)).toEqual({ edits: new Set([5, 6]), unknown: 4 });
    expect(inFilm(map([row(5), undo(6, 2)]), 6).unknown).toBe(2);
  });

  it("counts what going somewhere takes out and brings back, and says it only when it knows", () => {
    const rows = [made, row(1), row(2, { author: "claude-code" }), row(3), undo(4, 3), row(5)];
    expect(inWords(difference(map(rows), 5, 1))).toEqual(["Takes out 2 edits", "1 of yours, 1 by Claude Code. They stay in this list."]);
    expect(inWords(difference(map(rows), 5, 3))).toEqual(["Takes out 1 edit, brings back 1 edit", "Yours. They stay in this list."]);
    expect(inWords(difference(map(rows), 5, 5))[0]).toBe("Changes nothing");
    // Undone, with nothing since.
    expect(inWords(difference(map(rows.slice(0, 5)), 4, 3))).toEqual(["Brings back 1 edit", "Everything else stays as it is."]);
    // Step 9 goes back to one that isn't read yet.
    expect(difference(map([row(8), back(9, 2), row(10)]), 10, 8)).toBeNull();
    expect(inWords(null)[0]).toBe("Makes the film as it was then");
  });
});

describe("the lines of the list", () => {
  const claude = { author: "tomada-desktop-agent-claude" };
  const show = (rows: HistoryRow[], requests?: Map<number, { id: string; text: string }>) => linesOf([...rows].reverse(), requests).map((l) => `${l.name}${l.rows.length > 1 ? ` (${l.rows.length})` : ""}`);

  it("puts an agent's steps for one request in one line, by the request's words", () => {
    const rows = [made, row(1, { label: "Add street.mov" }), row(2, { ...claude, label: "Cut a pause" }), row(3, { ...claude, label: "Cut a pause" }), row(4, { ...claude, label: "Put the title behind" })];
    const chats = [
      {
        messages: [
          { id: "u1", role: "user" as const, text: "Cut the\npauses", at: 0, references: [] },
          { id: "a1", role: "agent" as const, text: "", at: 0, references: [], activity: { status: "done" as const, steps: [], asks: [], edits: 2, landed: [2, 3] } },
          { id: "u2", role: "user" as const, text: "Title behind them", at: 0, references: [] },
          { id: "a2", role: "agent" as const, text: "", at: 0, references: [], activity: { status: "done" as const, steps: [], asks: [], edits: 1, landed: [4] } },
        ],
      },
    ];
    expect(show(rows, requestsOf(chats))).toEqual(["Title behind them", "Cut the pauses (2)", "Added street.mov", "Project created"]);
    // Without the chats: what it did without a longer pause, by its newest step.
    expect(show(rows)).toEqual(["Put the title behind (3)", "Added street.mov", "Project created"]);
    expect(show([made, row(1, claude), row(30, { ...claude, parent: 1 })])).toHaveLength(3);
    // Nor are two agents' steps one line.
    expect(show([made, row(1, claude), row(2, { author: "codex" })])).toHaveLength(3);
  });

  it("puts the same edit by hand again and again in one line, and gives undo and redo none", () => {
    const nudge = { label: "Move Shade" };
    expect(show([made, row(1, nudge), row(2, nudge), undo(3, 2), redo(4, 3), row(5, nudge), row(6, { label: "Move FrameAI" })])).toEqual(["Moved FrameAI", "Moved Shade (3)", "Project created"]);
    // Two steps that don't say what they did are not the same one.
    const { label: _, ...bare } = row(1);
    expect(show([made, bare, { ...bare, id: 2, parent: 1 }])).toHaveLength(3);
  });

  it("keeps a line's key while it grows, so that an open one stays open", () => {
    const rows = [row(2, claude), row(1, claude), made];
    const key = linesOf(rows)[0]!.key;
    expect(linesOf([row(3, claude), ...rows])[0]!.key).toBe(key);
  });

  it("says where a step went back to, by the name that is in the list", () => {
    const rows = [made, row(1, { label: "Delete street.mov" }), row(2, { ...claude, label: "One" }), row(3, { ...claude, label: "Two" }), back(4, 3), back(5, 2), back(6, 1), back(7, 0)];
    expect(show(rows).slice(0, 4)).toEqual(["Went back to the start", "Went back to “Deleted street.mov”", "Went back to “One”", "Went back to “Two”"]);
    expect(show([back(9, 2)])).toEqual(["Went back to an earlier step"]);
  });

  it("says what a step without a label did, in words", () => {
    const { label: _, ...bare } = row(1);
    expect(rowName({ ...bare, changes: { video_clips: { added: 3 }, cues: { removed: 1, changed: 2 } } })).toBe("Added 3 video clips, removed 1 caption, changed 2 captions");
    expect(rowName({ ...bare, changes: { other: ["canvas"] } })).toBe("Changed settings of the film");
    expect(rowName(bare)).toBe("Changed the film");
  });

  it("knows whose a step is", () => {
    expect([undefined, PERSON, "tomada-desktop-agent-claude", "claude-code", "codex-mcp-client", "tomada-desktop-agent", "someone"].map(whoOf)).toEqual(["you", "you", "claude", "claude", "codex", "agent", "agent"]);
    expect(["tomada-desktop-agent-claude", "tomada-desktop-agent-codex", "tomada-desktop-agent", "someone"].map((author) => whoName({ author }))).toEqual(["Claude Code", "Codex", "An agent", "someone"]);
  });
});
