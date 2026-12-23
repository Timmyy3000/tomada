import { memo, type ReactNode } from "react";

/** Part of a big component, drawn again only when one of `deps` changes: they must name everything it shows and closes over. */
export const Keep = memo(
  function Keep({ children }: { deps: readonly unknown[]; children: () => ReactNode }) {
    return children();
  },
  (a, b) => a.deps.length === b.deps.length && a.deps.every((d, i) => Object.is(d, b.deps[i])),
);
