import { describe, expect, it } from "vitest";
import { LineSplitter, TailBuffer } from "../lines";

const bytes = (s: string) => new TextEncoder().encode(s);

describe("LineSplitter", () => {
  it("joins lines split across chunks and handles CRLF", () => {
    const s = new LineSplitter();
    expect(s.push(bytes('{"a":'))).toEqual([]);
    expect(s.push(bytes('1}\r\n{"b"'))).toEqual(['{"a":1}']);
    expect(s.push(bytes(":2}\n\n"))).toEqual(['{"b":2}', ""]);
    expect(s.flush()).toEqual([]);
  });

  it("keeps a multi-byte character split between chunks", () => {
    const s = new LineSplitter();
    const all = bytes("é✓\n");
    expect(s.push(all.slice(0, 1))).toEqual([]);
    expect(s.push(all.slice(1, 3))).toEqual([]);
    expect(s.push(all.slice(3))).toEqual(["é✓"]);
  });

  it("returns an unterminated last line on flush", () => {
    const s = new LineSplitter();
    s.push("tail");
    expect(s.flush()).toEqual(["tail"]);
    expect(s.flush()).toEqual([]);
  });
});

describe("TailBuffer", () => {
  it("keeps only the end, cut at a line start", () => {
    const t = new TailBuffer(10);
    t.push("line one\nline two\nend\n");
    expect(t.toString()).toBe("end\n");
  });
});
