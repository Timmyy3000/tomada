import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

/** A Web Audio stand-in that records the graph: each node's outputs and its gain. */
class FakeNode {
  out: FakeNode[] = [];
  /** Levels set for later, [level, at]; what is due now shows as the value. */
  later: [number, number][] = [];
  gain = {
    value: 1,
    cancelScheduledValues: () => void (this.later = []),
    setTargetAtTime: (v: number, at: number) => void (at > 0 ? this.later.push([v, at]) : (this.gain.value = v)),
  };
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
  sampleRate: number;
  constructor(opts?: { sampleRate?: number }) {
    made = [];
    this.sampleRate = opts?.sampleRate ?? 48000;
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
  closed = false;
  close() {
    this.closed = true;
    return Promise.resolve();
  }
  addEventListener() {}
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

describe("a sound's end", () => {
  it("is set ahead on the sound's clock, and taken back when the element plays something else", async () => {
    const mixer = await import("../mixer");
    const el = document.createElement("audio");
    mixer.setLevel(el, 0.8, "A1", 0.1);
    const own = made.find((n) => n.later.length)!;
    expect([own.gain.value, own.later]).toEqual([0.8, [[0, 0.1]]]);
    mixer.setLevel(el, 0.8, "A1", 0.05);
    expect(own.later).toEqual([[0, 0.05]]);
    mixer.setLevel(el, 0.8, "A1", -0.01); // past it: silent now
    expect([own.gain.value, own.later]).toEqual([0, []]);
    mixer.setLevel(el, 0.8, "A1");
    expect([own.gain.value, own.later]).toEqual([0.8, []]);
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

describe("scheduled preview sound's route (0046)", () => {
  it("makes the context at the project's rate and plays the engine's mix at unity, past the master, into the master meters", async () => {
    const mixer = await import("../mixer");
    mixer.setMasterLevel(0.5);
    const route = mixer.scheduledRoute(44100)!;
    expect(route.ctx.sampleRate).toBe(44100);
    const sum = route.sum as unknown as FakeNode;
    const monitor = route.monitor as unknown as FakeNode;
    expect(sum.out).toContain(monitor);
    expect(monitor.out.map((n) => n.kind)).toEqual(["destination"]);
    // Not through the master: the engine already applied it.
    expect(sum.out).not.toContain(masterNode());
    expect(sum.out.some((n) => n !== monitor && n.out.some((o) => o.kind === "splitter"))).toBe(true);
    expect(mixer.scheduledRoute(44100)).toBe(route);
  });

  it("falls back to media elements when the context already runs at another rate", async () => {
    const mixer = await import("../mixer");
    mixer.setLevel(document.createElement("audio"), 1, "A1"); // the elements' context, at the device rate
    expect(mixer.scheduledRoute(44100)).toBeNull();
    expect(mixer.scheduledRoute(48000)).not.toBeNull();
  });

  it("says per-track meters are unavailable while the engine mixes, and still reads the master", async () => {
    const mixer = await import("../mixer");
    mixer.scheduledRoute(48000);
    mixer.setTrackMetersUnavailable(true);
    const r = mixer.readMeters();
    expect(r.tracksUnavailable).toBe(true);
    expect(r.master).toHaveLength(2);
    mixer.setTrackMetersUnavailable(false);
    expect(mixer.readMeters().tracksUnavailable).toBeUndefined();
  });
});

describe("output device change (0046)", () => {
  it("replaces the context when the outputs change, not when a microphone comes and goes", async () => {
    let outputs = [{ kind: "audiooutput", deviceId: "default", groupId: "speakers" }];
    let fire = () => {};
    vi.stubGlobal("navigator", {
      mediaDevices: {
        enumerateDevices: async () => outputs,
        addEventListener: (_: string, f: () => void) => (fire = f),
      },
    });
    const mixer = await import("../mixer");
    const changed = vi.fn();
    mixer.onOutputChange(changed);
    const first = mixer.scheduledRoute(48000)!;
    await new Promise((r) => setTimeout(r, 0)); // the first device list is read
    outputs = [...outputs, { kind: "audioinput", deviceId: "mic", groupId: "usb" }];
    fire();
    await new Promise((r) => setTimeout(r, 0));
    expect(changed).not.toHaveBeenCalled();
    expect(mixer.scheduledRoute(48000)).toBe(first);

    outputs = [{ kind: "audiooutput", deviceId: "default", groupId: "headphones" }];
    fire();
    await vi.waitFor(() => expect(changed).toHaveBeenCalledTimes(1));
    expect((first.ctx as unknown as FakeContext).closed).toBe(true);
    const next = mixer.scheduledRoute(48000)!;
    expect(next.ctx).not.toBe(first.ctx);
    // The epoch tells the viewer to make its elements again: a new element joins the new context and is heard.
    expect(mixer.outputEpoch()).toBe(1);
    mixer.setLevel(document.createElement("audio"), 0.5, "A1");
    const sources = made.filter((n) => n.kind === "source");
    expect(sources).toHaveLength(1);
    expect(sources[0]!.out[0]!.gain.value).toBe(0.5);
  });
});
