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

/** A report as it was sent. */
export interface SentFeedback {
  /** ms */
  at: number;
  kind: "bug" | "problem" | "idea";
  text: string;
}
