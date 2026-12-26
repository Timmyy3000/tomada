import { useEffect, useRef, useState } from "react";
import { ArrowDownToLine, X } from "lucide-react";
import { openReleasePage } from "../../adapter/host/host";
import { Button, IconButton } from "../../components/Button";
import { Popover } from "../../components/Popover";
import { useEditor } from "../../state/store";
import { later, useOffer, useUpdates } from "./updates";
import { keepFocus, Updating, useBegin } from "./Updating";
import styles from "./UpdateButton.module.css";

/** In the top bar while a newer Tomada is out: one press gets it. What it does then hangs under it, and can be closed. */
export function UpdateButton() {
  const offer = useOffer();
  return offer && <Offer key={offer.version} version={offer.version} says={offer.says} />;
}

function Offer({ version, says }: { version: string; says: string }) {
  const step = useUpdates((s) => (s.step?.version === version ? s.step : null));
  const waits = useEditor((s) => s.busyWith());
  const begin = useBegin(version);
  const [open, setOpen] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const self = useRef<HTMLSpanElement>(null);
  const card = useRef<HTMLDivElement>(null);
  // It is at the end of the page: the keyboard goes there with it, and Escape brings it back.
  useEffect(() => {
    if (open) card.current?.focus();
  }, [open]);
  const wrong = step?.at === "failed" || (step?.at === "ready" && step.trouble);
  /** What it says by itself once something has to be done. */
  const news = wrong ? "Not updated" : step?.at === "ready" ? (waits ? "Update waits" : "Restart to update") : null;
  const words = news ?? (step?.at === "loading" ? `Updating ${step.percent}%` : step?.at === "installing" ? "Updating…" : "Update");
  return (
    <span ref={self} className={styles.offer} data-update="">
      <Popover
        open={open}
        onClose={() => setOpen(false)}
        label={`Update to Tomada ${version}`}
        align="end"
        placement="below"
        trigger={
          <Button
            data-popover-trigger=""
            className={styles.button}
            aria-haspopup="dialog"
            aria-expanded={open}
            title={`Update to Tomada ${version}`}
            onClick={() => {
              if (!step) begin(setProblem);
              setOpen(!open || !step);
            }}
          >
            <ArrowDownToLine size={15} aria-hidden />
            <span className={styles.words}>{words}</span>
          </Button>
        }
      >
        <div ref={card} className={styles.card} data-update="" tabIndex={-1} onClick={keepFocus}>
          <h3>Tomada {version}</h3>
          {says && <p className="selectable">{says}</p>}
          <button type="button" className={styles.link} onClick={() => void openReleasePage(version).catch((e: Error) => setProblem(e.message))}>
            What’s new
          </button>
          {problem && (
            <p role="alert" className={styles.problem}>
              {problem}
            </p>
          )}
          <Updating version={version} />
        </div>
      </Popover>
      {!open && (
        <span role="status" className="visually-hidden">
          {news}
        </span>
      )}
      {step?.at !== "loading" && step?.at !== "installing" && (
        <IconButton
          label="Not now: offer it again in a week"
          className={styles.later}
          onClick={() => {
            // This goes away with its press: the keyboard goes on with what comes after it.
            const next = [...(self.current?.closest("header")?.querySelectorAll("button") ?? [])].find((b) => !b.disabled && !!(self.current!.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) && !self.current!.contains(b));
            later(version);
            next?.focus();
          }}
        >
          <X size={14} />
        </IconButton>
      )}
    </span>
  );
}
