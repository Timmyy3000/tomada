import { useEffect, useState } from "react";
import { openPage } from "../../adapter/host/host";
import { Button } from "../../components/Button";
import type { FeedbackSent, SentFeedback } from "../../domain/sharing";
import { COMPUTER } from "../../platform";
import { useEditor } from "../../state/store";
import { relativeDay } from "../home/homeLogic";
import sharingCss from "../sharing/Sharing.module.css";
import { useSharing } from "../../state/sharing";
import { SharingSwitches, UNSAVED } from "../sharing/SharingSwitches";
import styles from "./SettingsDialog.module.css";

const KINDS: Record<SentFeedback["kind"], string> = { bug: "Bug", problem: "Problem", idea: "Idea" };

const NOT = { waits: ", not sent yet", refused: ", not received" } as const;

/** "Today" in the middle of a sentence; a date stays as it is. */
const lower = (day: string) => (/^(Today|Yesterday)/.test(day) ? day.toLowerCase() : day);

/** What Tomada sends us from this computer, whether it may, and what agents have sent. */
export function Privacy() {
  const client = useEditor((s) => s.client);
  const { sharing, problem, choose, read } = useSharing();
  const [sent, setSent] = useState<FeedbackSent | "failed" | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => {
    let here = true;
    void client.feedbackSent?.().then((s) => here && setSent(s), () => here && setSent("failed"));
    return () => {
      here = false;
    };
    // Read again with the rest, as it fails when the engine has stopped; and once feedback is turned off, which deletes what waits.
  }, [client, problem, sharing?.feedback]);
  if (!sharing)
    return problem ? (
      <div role="alert">
        <p className={styles.problem}>Tomada couldn’t read what is sent from here.</p>
        <Button onClick={read}>Try again</Button>
      </div>
    ) : null;
  return (
    <>
      <section className={sharingCss.page}>
        {sharing.off && <p role="status">{sharing.off === "test" ? "This is a test version of Tomada. It sends nothing." : `Turned off by a setting on this ${COMPUTER} (TOMADA_TELEMETRY, DO_NOT_TRACK or CI). Tomada sends nothing.`}</p>}
        <SharingSwitches sharing={sharing} explained onChange={choose} />
        <div>
          <div className={sharingCss.line}>New versions</div>
          <p className={sharingCss.help}>Tomada asks GitHub which there are, and sends nothing about you or your projects. It downloads none by itself.</p>
        </div>
        {(problem === "unsaved" || failed) && (
          <p role="alert" className={styles.problem}>
            {failed ?? UNSAVED}
          </p>
        )}
        <Button onClick={() => void openPage("telemetry").then(() => setFailed(null), (e: Error) => setFailed(e.message))}>Everything that is sent</Button>
      </section>
      <section aria-labelledby="feedback-sent">
        <h3 id="feedback-sent" className={sharingCss.heading}>
          Feedback from this {COMPUTER}
        </h3>
        {sent === "failed" ? (
          <p className={styles.help}>Tomada couldn’t read this just now.</p>
        ) : sent?.reports?.length ? (
          <>
          {sent.reports.some((f) => f.not === "waits") && <p className={styles.help}>What isn’t sent yet is deleted when you turn feedback off.</p>}
          <ul className={sharingCss.sent}>
            {sent.reports.map((f, i) => (
              <li key={i}>
                <p className={sharingCss.meta}>
                  {KINDS[f.kind] ?? "Feedback"}, {lower(relativeDay(f.at))}
                  {f.not && NOT[f.not]}
                </p>
                <p className="selectable">{f.text}</p>
              </li>
            ))}
          </ul>
          </>
        ) : (
          sent && <p className={`selectable ${styles.help}`}>{sent.count ? `${sent.count} sent.${sent.file ? ` You can read ${sent.count === 1 ? "it" : "them"} in ${sent.file}` : ""}` : "None yet."}</p>
        )}
      </section>
    </>
  );
}
