import { useEffect, useState } from "react";
import { Button } from "../../components/Button";
import { openPage } from "../../adapter/host/host";
import { SharingSwitches } from "./SharingSwitches";
import { useSharing } from "./useSharing";
import css from "./Sharing.module.css";

/** The person has read it and pressed OK. That it was shown is the engine's to know: `told`. */
const READ_KEY = "tomada.sharing.read";
const read = () => {
  try {
    return localStorage.getItem(READ_KEY) === "1";
  } catch {
    return false;
  }
};

/** Said on Home before anything is sent, also after an update from a version that sent nothing. Nothing waits for it. */
export function SharingNotice() {
  const { sharing, problem, change } = useSharing();
  const [done, setDone] = useState(read);
  const [failed, setFailed] = useState<string | null>(null);
  const shown = !!sharing && !sharing.off && !done;
  const told = sharing?.told;
  useEffect(() => {
    if (!shown || told) return;
    // On screen, not only loaded: a window behind or minimised has told no one.
    const tell = () => {
      if (document.visibilityState !== "visible") return;
      document.removeEventListener("visibilitychange", tell);
      change({ told: true });
    };
    document.addEventListener("visibilitychange", tell);
    tell();
    return () => document.removeEventListener("visibilitychange", tell);
  }, [shown, told]); // eslint-disable-line react-hooks/exhaustive-deps
  if (!shown) return null;
  const ok = () => {
    try {
      localStorage.setItem(READ_KEY, "1");
    } catch {
      // It is said again next time.
    }
    setDone(true);
  };
  return (
    <aside className={css.band} aria-labelledby="sharing-title">
      <div className={css.says}>
        <h2 id="sharing-title">Tomada counts how it’s used, not who uses it</h2>
        <p>
          Once a day: the version, your system, and which chat programs and models were used. No name, no ID, nothing from your films. Agents can also report what went wrong in Tomada; names and file names we find are taken out first. Nothing is sent before you next start Tomada.
        </p>
        {(problem ?? failed) && (
          <p role="alert" className={css.problem}>
            {problem ?? failed}
          </p>
        )}
      </div>
      <div className={css.switches}>
        <SharingSwitches sharing={sharing} onChange={change} />
      </div>
      <div className={css.acts}>
        <Button onClick={ok}>OK</Button>
        <Button variant="quiet" onClick={() => void openPage("telemetry").catch((e: Error) => setFailed(e.message))}>
          Everything that is sent
        </Button>
      </div>
    </aside>
  );
}
