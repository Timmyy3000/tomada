import { useCallback } from "react";
import type { AgentActivity } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { lightSteps } from "../timeline/agentWork";

/**
 * What shows on the timeline once more all that a turn changed: by the steps it made, so nothing the person or another
 * agent did meanwhile. While it works each change shows by itself (features/timeline/agentWork.ts).
 */
export function useChanged({ landed }: AgentActivity): () => void {
  const api = useEditorApi();
  return useCallback(() => {
    if (landed && !api.getState().playing) lightSteps(landed);
  }, [api, landed]);
}
