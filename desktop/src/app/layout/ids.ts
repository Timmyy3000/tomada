import type { Side } from "./types";

/** DOM ids for the side columns and their stacks, so controls elsewhere (the rail) can point at them. */
export const COLUMN_ID: Record<Side, string> = { left: "left-panels", right: "right-panels" };
export const stackId = (side: Side, stackIndex: number) => `stack-${side}-${stackIndex}`;
