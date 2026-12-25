import { create } from "zustand";
import type { AgentProviderId } from "../../state/store";

/** Where the setup begins: at the choice, or with one of the two: it is missing, or refused the person. */
export interface SetupFrom {
  provider?: AgentProviderId;
  /** It just refused a request: the sign-in has run out, or the plan doesn't include it. */
  refused?: "signIn" | "plan";
}

export const useChatSetup = create<{ from: SetupFrom | null }>()(() => ({ from: null }));
export const openChatSetup = (from: SetupFrom = {}) => useChatSetup.setState({ from });
export const closeChatSetup = () => useChatSetup.setState({ from: null });
