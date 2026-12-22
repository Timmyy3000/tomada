import { useEffect, useRef, useState, type MutableRefObject, type ReactNode } from "react";
import type { FramePart, FrameParts } from "../../adapter/client";
import type { Layer } from "../../domain/layers";
import type { Frames, Id, Project } from "../../domain/types";
import { useEditor } from "../../state/store";
import type { Box } from "./layerBoxes";
import styles from "./Viewer.module.css";

/** Something selected in passing isn't fetched. */
const SETTLES_MS = 120;

interface Parts {
  got: FrameParts;
  /** What they are of. */
  layers: Layer[] | undefined;
  frame: Frames;
  ids: string;
  /** Where the box was. */
  from: Box;
}

const ready = async (url: string) => {
  const img = new Image();
  img.src = url;
  await img.decode?.().catch(() => {});
};

/**
 * The picture that goes with a hand. Once something is selected its frame is fetched in parts: all without it, it alone,
 * and what is drawn between and over it. While the hand moves, and until the engine has drawn the frame as it then is, they are laid
 * over each other with its own where the hand has it. Without them (an older engine, or a hand that was quicker)
 * only the box moves.
 */
export function useCarried({ project, frame, ids, box, busy, waiting, settled, drawn }: { project: Project; frame: Frames; ids: Id[]; box: Box | null; busy: MutableRefObject<boolean>; waiting: MutableRefObject<number>; settled: number; drawn: boolean }): {
  /** The hand has it in `at`, turned by `turn` degrees. */
  to: (at: Box, turn: number) => void;
  /** The hand has given up: it is back in `at`. */
  back: (at: Box, turn: number) => void;
  picture: ReactNode;
} {
  const client = useEditor((s) => s.client);
  const { layers, frame: canvas } = project.sequence;
  const key = ids.join("|");
  const parts = useRef<Parts | null>(null);
  const [carry, setCarry] = useState<(Parts & { at: Box; turn: number }) | null>(null);

  useEffect(() => {
    parts.current = null;
    if (!box || !key || !client.frameParts || !drawn) return;
    const stop = new AbortController();
    const timer = setTimeout(async () => {
      const got = await client.frameParts!(project.id, key.split("|"), frame, stop.signal).catch(() => null);
      if (!got || stop.signal.aborted) return;
      await Promise.all([got.rest, ...got.runs.map((r) => r.url)].map(ready));
      if (!stop.signal.aborted) parts.current = { got, layers, frame, ids: key, from: box };
    }, SETTLES_MS);
    return () => {
      clearTimeout(timer);
      stop.abort();
    };
  }, [client, project.id, key, frame, layers, box, drawn]);

  // The engine's own picture is there, as things are now: it takes over.
  useEffect(() => {
    if (drawn && !busy.current && !waiting.current) setCarry(null);
  }, [drawn, settled, layers, frame, busy, waiting]);

  const to = (at: Box, turn: number) =>
    setCarry((c) => {
      if (c?.ids === key) return { ...c, at, turn };
      const p = parts.current;
      if (p && p.layers === layers && p.frame === frame && p.ids === key) return { ...p, at, turn };
      // Something else was let go just before: it stays where it was put, and of this only the box moves.
      return c;
    });
  const back = (at: Box, turn: number) => (waiting.current ? to(at, turn) : setCarry(null));

  if (!carry || carry.frame !== frame) return { to, back, picture: null };
  const { got, from, at, turn } = carry;
  const pct = (v: number, of: number) => `${(v / of) * 100}%`;
  const over = ({ x, y, width, height }: FramePart["region"]) => ({ left: pct(x, canvas.width), top: pct(y, canvas.height), width: pct(width, canvas.width), height: pct(height, canvas.height) });
  const moved = (r: FramePart["region"]) => {
    const by = (at.x1 - at.x0) / Math.max(1e-6, from.x1 - from.x0);
    const now = { x: at.x0 + (r.x - from.x0) * by, y: at.y0 + (r.y - from.y0) * by, width: r.width * by, height: r.height * by };
    // It turns about the middle of its box, as the box does.
    const origin = `${pct((at.x0 + at.x1) / 2 - now.x, now.width)} ${pct((at.y0 + at.y1) / 2 - now.y, now.height)}`;
    return { ...over(now), ...(turn ? { rotate: `${turn}deg`, transformOrigin: origin } : {}) };
  };
  return {
    to,
    back,
    picture: (
      <div className={styles.carried} data-carried aria-hidden>
        <img src={got.rest} alt="" style={{ inset: 0, width: "100%", height: "100%" }} />
        {got.runs.map((r) => (
          <img key={r.url} src={r.url} alt="" style={r.moves ? moved(r.region) : over(r.region)} data-carried-layers={r.moves || undefined} />
        ))}
      </div>
    ),
  };
}
