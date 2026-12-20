import { formatTime, frameAt, framesIn, framesToTime, parseTime, rational, spanFrames } from "../time";

const fps30 = parseTime("30");
const ntsc = parseTime("30000/1001");

describe("engine time", () => {
  it("parses and prints exact times in lowest terms", () => {
    expect(parseTime("3/2")).toEqual({ n: 3n, d: 2n });
    expect(parseTime("6/4")).toEqual({ n: 3n, d: 2n });
    expect(parseTime(2)).toEqual({ n: 2n, d: 1n });
    expect(parseTime("-1/3")).toEqual({ n: -1n, d: 3n });
    expect(formatTime(rational(10n, 5n))).toBe("2");
    expect(formatTime(rational(1n, -10n))).toBe("-1/10");
    expect(() => parseTime("1.5")).toThrow();
    expect(() => parseTime(1.5)).toThrow();
  });

  it("frames -> seconds is n / frame_rate, exactly", () => {
    expect(framesToTime(45, fps30)).toBe("3/2");
    expect(framesToTime(0, fps30)).toBe("0");
    expect(framesToTime(30, ntsc)).toBe("1001/1000");
    expect(framesToTime(1, ntsc)).toBe("1001/30000");
    expect(() => framesToTime(1.5, fps30)).toThrow();
  });

  it("round-trips on-grid times exactly", () => {
    for (const f of [0, 1, 29, 30, 31, 1799, 108_000]) {
      expect(frameAt(parseTime(framesToTime(f, fps30)), fps30)).toBe(f);
      expect(frameAt(parseTime(framesToTime(f, ntsc)), ntsc)).toBe(f);
    }
  });

  it("puts an off-grid time on the first frame at or after it (the engine's rule)", () => {
    expect(frameAt(parseTime("1/60"), fps30)).toBe(1); // 0.5 frame -> 1
    expect(frameAt(parseTime("1/10"), fps30)).toBe(3);
    expect(frameAt(parseTime("1"), ntsc)).toBe(30); // 29.97 -> 30
  });

  it("gives a clip's frames as the difference of its edges", () => {
    // start 1/60 (frame 0.5), duration 1/7: edges land on 1 and ceil(4.79) = 5.
    expect(spanFrames(parseTime("1/60"), parseTime("1/7"), fps30)).toEqual({ start: 1, duration: 4 });
    // Two clips that touch exactly share an edge frame: no gap, no overlap.
    const a = spanFrames(parseTime("0"), parseTime("7/30"), fps30);
    const b = spanFrames(parseTime("7/30"), parseTime("1"), fps30);
    expect(a.start + a.duration).toBe(b.start);
  });

  it("rounds source lengths down", () => {
    expect(framesIn(parseTime("2001/1000"), fps30)).toBe(60); // 60.03
    expect(framesIn(parseTime("752/375"), fps30)).toBe(60); // 60.16
    expect(framesIn(parseTime("1999/1000"), fps30)).toBe(59);
    expect(framesIn(parseTime("2"), ntsc)).toBe(59); // 59.94
  });
});
