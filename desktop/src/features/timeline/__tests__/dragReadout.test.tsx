import { render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { demoProject } from "../../../adapter/fixtures";
import { DragReadouts } from "../DragReadouts";
import { planMove } from "../editMath";

it("names the track a moved picture's sound goes to, beside the time", () => {
  const project = demoProject();
  const { sequence } = project;
  const picture = sequence.clips.find((c) => c.id === "c-interview")!;
  const sound = sequence.clips.find((c) => c.id === "c-interview-a")!;
  // Somebody else speaks where it goes.
  const { linkId: _own, ...voice } = { ...sound, id: "c-voice", start: sound.start + sound.duration };
  const taken = { ...project, sequence: { ...sequence, clips: [...sequence.clips, voice] } };
  const readout = (p: typeof project) => {
    const plan = planMove(p.sequence, [picture.id, sound.id], 60, { clipId: picture.id }, p.media);
    const drag = { kind: "move" as const, ids: [picture.id, sound.id], draggedId: picture.id, delta: 60, snap: null, plan, x: 10, y: 10 };
    const view = render(<DragReadouts {...({ project: p, fps: 30, drag, pickDrag: null, reorder: null, slot: null, fileSlot: null, pending: [] } as unknown as Parameters<typeof DragReadouts>[0])} />);
    const said = screen.getAllByRole("status").map((e) => [...e.childNodes].filter((n) => !(n as Element).classList?.contains("visually-hidden")).map((n) => n.textContent).join(" | ")).join();
    view.unmount();
    return said;
  };
  expect(readout(taken)).toMatch(/ · sound to A\d, a new track/);
  const muted = { ...taken, sequence: { ...taken.sequence, tracks: taken.sequence.tracks.map((t) => (t.id === sound.trackId ? { ...t, muted: true } : t)) } };
  expect(readout(muted)).toMatch(/ · sound to A\d, a new track, muted/);
  expect(readout(project)).not.toMatch(/sound to/);
});
