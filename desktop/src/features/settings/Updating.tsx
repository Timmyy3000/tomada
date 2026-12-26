import { useState } from "react";
import { Button } from "../../components/Button";
import { isMac } from "../../platform";
import { useEditor, useEditorApi } from "../../state/store";
import { byHand, dropUpdate, install, update, useUpdates, type Way } from "./updates";
import styles from "./SettingsDialog.module.css";

const TROUBLE = {
  offline: "The download broke off. Nothing was changed. Try again when you’re online.",
  missing: "Tomada couldn’t get this version by itself. Nothing was changed. You can download the installer and open it yourself.",
  // Not by the browser either: what isn't ours here isn't ours there.
  wrong: "The download isn’t the file we made, so Tomada threw it away. Nothing was changed. Try again later. If it stays like this, please tell us with Help > Report a problem.",
};
const NEXT = isMac
  ? "Your browser downloads Tomada. Open the file and drag Tomada onto Applications, in place of the old one. The first time you open it, allow it again in System Settings > Privacy & Security."
  : "Your browser downloads the installer. Open it when it’s there and follow its steps. If Windows warns you, choose More info, then Run anyway.";

/** What an update does before it closes the app, and has to ask first. */
export function useWay(): Way {
  const api = useEditorApi();
  return { settle: () => api.getState().settle(), busy: () => api.getState().busyWith() };
}

/** Begins an update to `version`: Tomada's own, or by the browser where it can't. `trouble` hears when that has none. */
export function useBegin(version: string): (trouble: (words: string) => void) => void {
  const possible = useUpdates((s) => s.possible);
  const way = useWay();
  return (trouble) => void (possible ? update(version, way) : byHand(version)).catch((e: Error) => trouble(e.message));
}

/** An update to a newer version, all the way. In Settings and under the button in the top bar. */
export function Updating({ version }: { version: string }) {
  const step = useUpdates((s) => s.step);
  const way = useWay();
  const begin = useBegin(version);
  const [problem, setProblem] = useState<string | null>(null);
  // Said again when an export, an agent's turn or a save begins or ends.
  const waits = useEditor((s) => s.busyWith());
  const download = (words: string, variant?: "primary") => (
    <Button variant={variant ?? "secondary"} onClick={() => void byHand(version).then(() => setProblem(null), (e: Error) => setProblem(e.message))}>
      {words}
    </Button>
  );
  const said = (words: string, alarm = false) => (
    <p role={alarm ? "alert" : "status"} className={alarm ? styles.problem : undefined}>
      {words}
    </p>
  );
  if (problem)
    return (
      <>
        {said(problem, true)}
        {download("Try again", "primary")}
      </>
    );
  if (step?.at === "loading")
    return (
      <>
        {said(`Downloading, ${step.percent}%`)}
        <progress className={styles.progress} aria-label={`Downloading Tomada ${version}`} max={100} value={step.percent} />
        <p>Then Tomada closes, installs it and opens again by itself.</p>
        <Button onClick={dropUpdate}>Stop</Button>
      </>
    );
  if (step?.at === "installing") return said("Closing Tomada to install it…");
  if (step?.at === "ready")
    return (
      <>
        {said(
          step.refused
            ? "Windows didn’t let Tomada install it. That can be Smart App Control, or a rule on this PC, because Tomada isn’t signed yet. Nothing was changed. You can keep using this version."
            : waits
              ? `Downloaded. ${waits}`
              : "Downloaded. Tomada closes, installs it and opens again. Your projects and settings stay.",
        )}
        <div className={styles.acts}>
          <Button variant="primary" disabled={!!waits} onClick={() => void install(way)}>
            {step.refused ? "Try again" : "Restart now"}
          </Button>
          <Button onClick={dropUpdate}>Not now</Button>
        </div>
      </>
    );
  if (step?.at === "byhand")
    return (
      <>
        {said(NEXT)}
        {download("Download again")}
      </>
    );
  const why = step?.at === "failed" ? step.why : null;
  return (
    <>
      {why && said(TROUBLE[why], true)}
      <div className={styles.acts}>
        {why === "missing" && download("Download the installer", "primary")}
        <Button variant={why === "missing" ? "secondary" : "primary"} onClick={() => begin(setProblem)}>
          {why ? "Try again" : "Update"}
        </Button>
        {why === "offline" && download("Download the installer")}
      </div>
    </>
  );
}
