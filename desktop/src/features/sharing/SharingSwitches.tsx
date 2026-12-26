import { Switch } from "../../components/Switch";
import type { Sharing } from "../../domain/sharing";
import css from "./Sharing.module.css";

export const SWITCHES = [
  { id: "usage", label: "Anonymous usage", help: "Once a day: the version, your system, how Tomada was installed, and which chat programs and models were used. No name, no ID, nothing from your films." },
  { id: "feedback", label: "Feedback from agents", help: "An agent can tell us about a bug in Tomada, or an idea, in a short text. It is told to leave out your film. Tomada takes out the names, file names, addresses and keys it finds, but it is free text. A copy of each is kept for you to read." },
] as const;

export const UNSAVED = "That wasn’t saved. The switches show how it is now.";

/** The two choices, the same on Home and in Settings. */
export function SharingSwitches({ sharing, explained, onChange }: { sharing: Sharing; /** With what each one sends. */ explained?: boolean; onChange: (choice: Partial<Pick<Sharing, "usage" | "feedback">>) => void }) {
  return SWITCHES.map(({ id, label, help }) => (
    <div key={id}>
      <div className={css.line}>
        <span>{label}</span>
        <Switch label={label} checked={sharing[id] && !sharing.off} disabled={!!sharing.off} onChange={(on) => onChange({ [id]: on })} />
      </div>
      {explained && <p className={css.help}>{help}</p>}
    </div>
  ));
}
