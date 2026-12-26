import { useEffect, useState } from "react";
import { openPage } from "../../adapter/host/host";
import { Button } from "../../components/Button";
import type { FeedbackSent, SentFeedback } from "../../domain/sharing";
import { COMPUTER } from "../../platform";
import { useEditor } from "../../state/store";
import { relativeDay } from "../home/homeLogic";
import sharingCss from "../sharing/Sharing.module.css";
import { SharingSwitches } from "../sharing/SharingSwitches";
import { useSharing } from "../sharing/useSharing";
import styles from "./SettingsDialog.module.css";

const KINDS: Record<SentFeedback["kind"], string> = { bug: "Bug", problem: "Problem", idea: "Idea" };

/** "Today" in the middle of a sentence; a date stays as it is. */
const lower = (day: string) => (/^(Today|Yesterday)/.test(day) ? day.toLowerCase() : day);

/** What Tomada sends us from this computer, whether it may, and what agents have sent. */
export function Privacy() {
  const client = useEditor((s) => s.client);
  const { sharing, problem, change } = useSharing();
  const [sent, setSent] = useState<FeedbackSent | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    let here = true;
    void client.feedbackSent?.().then((s) => here && setSent(s), () => {});
    return () => {
      here = false;
    };
  }, [client]);
  if (!sharing) return null;
  return (
    <>
      <section className={sharingCss.page}>
        {sharing.off && <p role="status">{sharing.off === "test" ? "This is a test version of Tomada. It sends nothing." : `Turned off by a setting on this ${COMPUTER} (TOMADA_TELEMETRY or DO_NOT_TRACK). Tomada sends nothing.`}</p>}
        <SharingSwitches sharing={sharing} explained onChange={change} />
        {(problem ?? failed) && (
          <p role="alert" className={styles.problem}>
            {problem ?? failed}
          </p>
        )}
        <Button onClick={() => void openPage("telemetry").then(() => setFailed(null), (e: Error) => setFailed(e.message))}>Everything that is sent</Button>
      </section>
      <section aria-labelledby="feedback-sent">
        <h3 id="feedback-sent" className={sharingCss.heading}>
          Feedback sent from this {COMPUTER}
        </h3>
        {sent?.reports?.length ? (
          <ul className={sharingCss.sent}>
            {sent.reports.map((f, i) => (
              <li key={i}>
                <p className={sharingCss.meta}>
                  {KINDS[f.kind] ?? "Feedback"}, {lower(relativeDay(f.at))}
                </p>
                <p className="selectable">{f.text}</p>
              </li>
            ))}
          </ul>
        ) : (
          sent && <p className={`selectable ${styles.help}`}>{sent.count ? `${sent.count} sent.${sent.file ? ` You can read ${sent.count === 1 ? "it" : "them"} in ${sent.file}` : ""}` : "None yet."}</p>
        )}
      </section>
    </>
  );
}
