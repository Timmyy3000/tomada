import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

/** A Web Audio stand-in that records the graph: each node's outputs and its gain. */
class FakeNode {
  out: FakeNode[] = [];
  gain = { value: 1, setTargetAtTime(v: number) { this.value = v; } };
  constructor(readonly kind: string) {}
  connect(to: FakeNode) {
    this.out.push(to);
    return to;
  }
  disconnect() {
    this.out = [];
  }
  getFloatTimeDomainData() {}
}

let made: FakeNode[] = [];
class FakeContext {
  currentTime = 0;
  state = "running";
  destination = new FakeNode("destination");
  constructor() {
    made = [];
  }
  private node(kind: string) {
    const n = new FakeNode(kind);
    made.push(n);
    return n;
  }
  createGain = () => this.node("gain");
  createAnalyser = () => this.node("analyser");
  createChannelSplitter = () => this.node("splitter");
  createMediaElementSource = () => this.node("source");
}

/** The master: the gain that feeds the speakers. */
const masterNode = () => made.find((n) => n.kind === "gain" && n.out.some((o) => o.kind === "destination"))!;

beforeEach(() => {
  vi.resetModules();
  vi.stubGlobal("AudioContext", FakeContext);
});
afterEach(() => vi.unstubAllGlobals());

describe("preview master level", () => {
  it("applies a level set before the context exists, and one set after", async () => {
    const mixer = await import("../mixer");
    mixer.setMasterLevel(0.5); // no context yet
    mixer.setLevel(document.createElement("audio"), 1, "A1"); // creates it
    expect(masterNode().gain.value).toBe(0.5);
    mixer.setMasterLevel(0.25);
    expect(masterNode().gain.value).toBe(0.25);
  });

  it("routes every track bus into the master", async () => {
    const mixer = await import("../mixer");
    mixer.setLevel(document.createElement("audio"), 1, "A1");
    mixer.setLevel(document.createElement("audio"), 1, "A2");
    const master = masterNode();
    const buses = made.filter((n) => n.kind === "analyser" && n.out.includes(master));
    expect(buses).toHaveLength(2);
    // Each element reaches its bus through its own gain.
    for (const bus of buses) expect(made.some((n) => n.kind === "gain" && n.out.includes(bus))).toBe(true);
  });
});

describe("meter bypass (diagnosis flag)", () => {
  afterEach(() => localStorage.removeItem("tomada.debug.noMeters"));

  it("puts no analyser in the graph and sends each element's gain straight to the master", async () => {
    localStorage.setItem("tomada.debug.noMeters", "1");
    const mixer = await import("../mixer");
    mixer.setLevel(document.createElement("audio"), 1, "A1");
    expect(made.filter((n) => n.kind === "analyser" || n.kind === "splitter")).toEqual([]);
    const master = masterNode();
    expect(made.some((n) => n !== master && n.kind === "gain" && n.out.includes(master))).toBe(true);
  });
});
