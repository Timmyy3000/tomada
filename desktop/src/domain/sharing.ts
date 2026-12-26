/** What this computer sends us, and whether the person was told (docs/telemetry.md). The engine keeps it and does the sending. */
export interface Sharing {
  /** Anonymous counts of how Tomada is used. */
  usage: boolean;
  /** Reports an agent writes about Tomada itself. */
  feedback: boolean;
  /** The app has said so on this computer. Nothing is sent before the start after that. */
  told: boolean;
  /** Nothing is sent whatever the switches say: a test version, or a variable set on this computer. */
  off?: "test" | "variable";
}

/** What agents sent from here. */
export interface FeedbackSent {
  count: number;
  /** The newest first; absent when the engine only says how many. */
  reports?: SentFeedback[];
  /** Where a copy of each is kept, by the engine alone. */
  file?: string;
}

/** A report as it was sent, or will be. */
export interface SentFeedback {
  /** When it was written, in ms. */
  at: number;
  /** It hasn't gone yet, or we didn't take it. */
  not?: "waits" | "refused";
  kind: "bug" | "problem" | "idea";
  text: string;
}
