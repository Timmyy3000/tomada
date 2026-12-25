import { create } from "zustand";
import type { AgentProviderId } from "../../state/store";

/** Where the setup begins: at the choice, or with one of the two: it is missing, or refused the person. */
export interface SetupFrom {
  provider?: AgentProviderId;
  /** It refused for the plan, which doesn't include it. */
  plan?: boolean;
}

export const useChatSetup = create<{ from: SetupFrom | null }>()(() => ({ from: null }));
export const openChatSetup = (from: SetupFrom = {}) => useChatSetup.setState({ from });
export const closeChatSetup = () => useChatSetup.setState({ from: null });
