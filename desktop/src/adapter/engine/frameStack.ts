/** One thing of a frame as layer_inspect lists them: a layer, or a clip. */
export interface StackItem {
  layer?: string;
  clip?: string;
}
/** An unbroken run of the drawing order that is moved by the hand, or stays. */
export interface StackRun {
  moves: boolean;
  items: StackItem[];
}

/** More pictures than this take longer to fetch than a hand waits. */
const MOST_RUNS = 7;

/**
 * The frame from the lowest of `ids` up, as runs that move and runs that stay, lowest first: laid over the frame without
 * any of them they are the frame again, also with something between two that move. Empty when none of `ids` shows; null
 * when it takes too many pictures, or when a clip of `dissolving` is among them, which alone can come out empty.
 */
export function stackOf(items: readonly StackItem[], ids: readonly string[], dissolving: readonly string[] = []): StackRun[] | null {
  const mine = (i: StackItem) => i.layer !== undefined && ids.includes(i.layer);
  const lowest = items.findLastIndex(mine);
  const runs: StackRun[] = [];
  for (const { layer, clip } of items.slice(0, lowest + 1).reverse()) {
    if (clip !== undefined && dissolving.includes(clip)) return null;
    const item = layer !== undefined ? { layer } : { clip: clip! };
    const moves = mine(item);
    const last = runs.at(-1);
    if (last?.moves === moves) last.items.push(item);
    else runs.push({ moves, items: [item] });
  }
  return runs.length > MOST_RUNS ? null : runs;
}
