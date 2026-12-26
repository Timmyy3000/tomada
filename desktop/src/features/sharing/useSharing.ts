import { useEffect } from "react";
import { create } from "zustand";
import type { TomadaClient } from "../../adapter";
import type { Sharing } from "../../domain/sharing";
import { useEditor } from "../../state/store";

interface Known {
  of: TomadaClient | null;
  sharing: Sharing | null;
  problem: string | null;
}
/** One for Home and Settings: a switch turned in one is turned in the other. */
const useKnown = create<Known>(() => ({ of: null, sharing: null, problem: null }));

/** What is sent from this computer, and how to change it. Null until it is known, and for a client that sends nothing. */
export function useSharing(): { sharing: Sharing | null; problem: string | null; change: (patch: Partial<Sharing>) => void } {
  const client = useEditor((s) => s.client);
  const { of, sharing, problem } = useKnown();
  const mine = () => useKnown.getState().of === client;
  useEffect(() => {
    if (!mine()) useKnown.setState({ of: client, sharing: null, problem: null });
    if (client.unsupported("sharing") !== null) return;
    void client.sharing?.().then((s) => mine() && useKnown.setState({ sharing: s }), () => {});
  }, [client]); // eslint-disable-line react-hooks/exhaustive-deps
  const change = (patch: Partial<Sharing>) => {
    useKnown.setState({ problem: null });
    void client.setSharing?.(patch).then((s) => mine() && useKnown.setState({ sharing: s }), () => mine() && useKnown.setState({ problem: "That wasn’t saved. Try again." }));
  };
  return of === client ? { sharing, problem, change } : { sharing: null, problem: null, change };
}
