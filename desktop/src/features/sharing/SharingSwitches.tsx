import { Switch } from "../../components/Switch";
import type { Sharing } from "../../domain/sharing";
import css from "./Sharing.module.css";

export const SWITCHES = [
  { id: "usage", label: "Anonymous usage", help: "Once a day: Tomada’s version, how it was installed, your system, and the chat programs and models used. No name, no ID, nothing from your films." },
  { id: "feedback", label: "Feedback from agents", help: "An agent can write to us about a bug or an idea. It is told to leave out your film, and Tomada takes out the names, file names, addresses and keys it finds, but one can slip through." },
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
