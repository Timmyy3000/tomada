import { useEffect } from "react";
import { create } from "zustand";
import type { TomadaClient } from "../adapter";
import type { Sharing } from "../domain/sharing";
import { useEditor } from "./store";

type Choice = Partial<Pick<Sharing, "usage" | "feedback">>;
interface Known {
  of: TomadaClient | null;
  sharing: Sharing | null;
  /** Whether the person had been told before this start; null until the engine has said. */
  toldBefore: boolean | null;
  /** A choice wasn't saved, or how things are couldn't be read. */
  problem: "unsaved" | "unread" | null;
}
const NOTHING: Omit<Known, "of"> = { sharing: null, toldBefore: null, problem: null };

/** What is sent from this computer. One for Home and Settings: a switch turned in one is turned in the other. */
const useKnown = create<Known>(() => ({ of: null, ...NOTHING }));
const isOf = (client: TomadaClient) => useKnown.getState().of === client;

/** Changes on their way to the engine, which takes them in turn. */
let underWay = 0;
let latest: Promise<unknown> = Promise.resolve();
/** Once each choice made so far is with the engine, or has failed: Tomada can close. */
export const sharingSaved = (): Promise<unknown> => latest;

const took = (client: TomadaClient, sharing: Sharing) =>
  isOf(client) && useKnown.setState((k) => ({ sharing, toldBefore: k.toldBefore ?? sharing.told, ...(k.problem === "unread" ? { problem: null } : {}) }));

export async function readSharing(client: TomadaClient): Promise<void> {
  if (client.unsupported("sharing") !== null || !client.sharing) return;
  if (!isOf(client)) useKnown.setState({ of: client, ...NOTHING });
  try {
    const now = await client.sharing();
    // A choice made meanwhile is newer than this.
    if (!underWay) took(client, now);
  } catch {
    if (isOf(client)) useKnown.setState({ problem: "unread" });
  }
}

/** Shown as chosen at once. What the engine has in the end is what counts, also when its answer didn't come. */
function choose(client: TomadaClient, choice: Choice): void {
  if (!client.setSharing) return;
  useKnown.setState((k) => ({ sharing: k.sharing && { ...k.sharing, ...choice }, problem: null }));
  underWay++;
  const done = client.setSharing(choice).then(
    (now) => void (--underWay || took(client, now)),
    async () => {
      underWay--;
      if (isOf(client)) useKnown.setState({ problem: "unsaved" });
      await readSharing(client);
    },
  );
  latest = Promise.all([latest, done]);
}

/** The person has seen the notice. Whether the engine knows it now. */
export async function tellSeen(client: TomadaClient): Promise<boolean> {
  try {
    const now = await client.setSharing!({ told: true });
    if (!underWay) took(client, now);
    return true;
  } catch {
    return false;
  }
}

const AGAIN_MS = 5000;
export function useSharing(): Omit<Known, "of"> & { choose: (choice: Choice) => void; read: () => void } {
  const client = useEditor((s) => s.client);
  const known = useKnown();
  const mine = known.of === client ? known : NOTHING;
  useEffect(() => void readSharing(client), [client]);
  // The engine may have stopped: it is asked again until it is back.
  useEffect(() => {
    if (mine.problem !== "unread") return;
    const timer = setInterval(() => void readSharing(client), AGAIN_MS);
    return () => clearInterval(timer);
  }, [client, mine.problem]);
  return { sharing: mine.sharing, toldBefore: mine.toldBefore, problem: mine.problem, choose: (choice) => choose(client, choice), read: () => void readSharing(client) };
}
