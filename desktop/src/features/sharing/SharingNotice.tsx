import { useEffect, useState } from "react";
import { Button } from "../../components/Button";
import { openPage } from "../../adapter/host/host";
import { tellSeen, useSharing } from "../../state/sharing";
import { useEditor } from "../../state/store";
import { SharingSwitches, UNSAVED } from "./SharingSwitches";
import css from "./Sharing.module.css";

const TITLE = "Tomada counts how it’s used, not who uses it";
/** The person has pressed OK. That they were told is the engine's to know: `told`. */
const READ_KEY = "tomada.sharing.read";
/** Also where nothing can be kept: until Tomada closes. */
let readNow = false;
const read = () => {
  try {
    return localStorage.getItem(READ_KEY) === "1";
  } catch {
    return false;
  }
};

/** It has to stand this long, in sight, before someone was told. Looked at each `LOOK_MS`. */
const SEEN_MS = 3000;
const LOOK_MS = 500;
/** Asked again after this long when the engine didn't take it. */
const RETRY_MS = 30_000;
/** Nothing lies over it, and no film is about to take Home's place. */
const inSight = () => document.visibilityState === "visible" && !document.querySelector('[role="dialog"], [role="alertdialog"], [data-busy]');

/** Said on Home before anything is sent, also after an update from a version that sent nothing. Nothing waits for it. */
export function SharingNotice() {
  const client = useEditor((s) => s.client);
  const { sharing, toldBefore, problem, choose } = useSharing();
  const [, setDone] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  // Read counts only together with the engine's own word: where that is gone, or never came, it is said again.
  const shown = !!sharing && !sharing.off && !readNow && !(toldBefore && read());
  const told = sharing?.told;
  useEffect(() => {
    if (!shown || told) return;
    let stood = 0;
    const timer = setInterval(() => {
      stood = inSight() ? stood + LOOK_MS : Math.min(stood, 0);
      if (stood < SEEN_MS) return;
      stood = SEEN_MS - RETRY_MS;
      void tellSeen(client);
    }, LOOK_MS);
    return () => clearInterval(timer);
  }, [client, shown, told]);
  const ok = () => {
    readNow = true;
    try {
      localStorage.setItem(READ_KEY, "1");
    } catch {
      // It is said again at the next start.
    }
    if (!told) void tellSeen(client);
    setDone(true);
    // This is gone then: the keyboard goes on with Home's first button.
    setTimeout(() => document.querySelector<HTMLElement>("main button")?.focus());
  };
  if (client.unsupported("sharing") !== null) return null;
  return (
    <>
      <p className="visually-hidden" role="status">
        {shown ? `${TITLE}. More at the end of this page.` : ""}
      </p>
      {shown && (
        <aside className={css.band} aria-labelledby="sharing-title">
          <div className={css.says}>
            <h2 id="sharing-title">{TITLE}</h2>
            <p>
              Once a day: the version, your system, and which chat programs and models were used. No name, no ID, nothing from your films. Agents can also report what went wrong in Tomada; names and file names we find are taken out first.
              {toldBefore === false && " Nothing is sent before you next start Tomada."}
            </p>
            {(problem === "unsaved" || failed) && (
              <p role="alert" className={css.problem}>
                {failed ?? UNSAVED}
              </p>
            )}
          </div>
          <div className={css.switches}>
            <SharingSwitches sharing={sharing} onChange={choose} />
          </div>
          <div className={css.acts}>
            <Button onClick={ok}>OK</Button>
            <Button variant="quiet" onClick={() => void openPage("telemetry").then(() => setFailed(null), (e: Error) => setFailed(e.message))}>
              Everything that is sent
            </Button>
          </div>
        </aside>
      )}
    </>
  );
}

/** For tests: as after a new start. */
export const forgetRead = () => void (readNow = false);
