import { useCallback, useEffect } from "react";
import { workOf, type Mark } from "../../domain/agentWork";
import type { AgentActivity, Id, Sequence } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { lightAgain } from "../timeline/agentWork";

/** The film as each turn found it, and what was different after it. */
const turns = new Map<Id, { from: Sequence; marks?: ReadonlyMap<string, Mark> }>();
/** An edit's last refresh can come a little after the turn's end. */
const SETTLE_MS = 400;

/**
 * Watches a turn, and gives what shows on the timeline all that it changed. While it works each change shows by itself
 * (features/timeline/agentWork.ts).
 */
export function useChanged(turn: Id, { status, edits }: AgentActivity): () => void {
  const api = useEditorApi();
  useEffect(() => {
    if (status === "working") {
      const seq = api.getState().project?.sequence;
      if (edits === 0 && seq) turns.set(turn, { from: seq });
      return;
    }
    const found = turns.get(turn);
    if (!found || found.marks || !edits) return;
    const timer = setTimeout(() => {
      const { project } = api.getState();
      if (project) found.marks = workOf(found.from, project.sequence, project.media)?.marks ?? new Map();
    }, SETTLE_MS);
    return () => clearTimeout(timer);
  }, [api, turn, status, edits]);
  return useCallback(() => {
    const marks = turns.get(turn)?.marks;
    if (marks && !api.getState().playing) lightAgain(marks);
  }, [api, turn]);
}
