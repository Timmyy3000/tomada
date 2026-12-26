import { useState, type MouseEvent } from "react";
import { Button } from "../../components/Button";
import { isMac } from "../../platform";
import { useEditor, useEditorApi } from "../../state/store";
import { byHand, dropUpdate, install, later as putAway, update, useUpdates, type Way } from "./updates";
import styles from "./SettingsDialog.module.css";

const TROUBLE = {
  offline: "The download broke off. Nothing was changed. Try again when you’re online.",
  missing: "Tomada couldn’t get this version by itself. Nothing was changed. You can download the installer and open it yourself.",
  // Not by the browser either: what isn't ours here isn't ours there.
  wrong: "The download isn’t the file we made, so Tomada threw it away. Nothing was changed. Try again later. If it stays like this, please tell us with Help > Report a problem.",
  refused: "Windows didn’t let Tomada install it. That can be Smart App Control, or a rule on this PC, because Tomada isn’t signed yet. Nothing was changed. You can keep using this version.",
  full: "There isn’t enough room on the disk to install it. Nothing was changed. Make some room, then try again.",
};
/** Edge keeps back what few people have downloaded, and shows no button for it until the file is pointed at. */
const NEXT = isMac
  ? "Your browser downloads Tomada. When it’s there, close Tomada, open the file and drag Tomada onto Applications, in place of the old one. If macOS stops it, allow it in System Settings > Privacy & Security."
  : "Your browser downloads the installer. If it holds the file back, point at it, press … and choose Keep, then Show more and Keep anyway. After that close Tomada, open the installer and follow its steps. If Windows warns you too, choose More info, then Run anyway.";

/** What the project's side has to say before Tomada closes. */
export function useWay(): Way {
  const api = useEditorApi();
  return { settle: () => api.getState().settle(), busy: () => api.getState().busyWith(), unsent: () => api.getState().unsent() };
}

/** Begins an update to `version`: Tomada's own, or by the browser where it can't. `trouble` hears why that has none, or null. */
export function useBegin(version: string): (trouble: (words: string | null) => void) => void {
  const possible = useUpdates((s) => s.possible);
  const way = useWay();
  return (trouble) => {
    trouble(null);
    void (possible ? update(version, way) : byHand(version)).catch((e: Error) => trouble(e.message));
  };
}

/** For what holds the card: a button that goes with its press leaves the keyboard here. On no button: the next key is nobody's yes. */
export function keepFocus(e: MouseEvent<HTMLElement>): void {
  const card = e.currentTarget;
  setTimeout(() => card.isConnected && document.activeElement === document.body && card.focus());
}

/** Not now. The button goes with it: the keyboard goes on with what comes after it in the top bar, unless a dialog is there. */
export function later(version: string): void {
  const mine = document.querySelector("header [data-update]");
  const next = [...(mine?.closest("header")?.querySelectorAll("button") ?? [])].find((b) => !b.disabled && !mine!.contains(b) && !!(mine!.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING));
  putAway(version);
  setTimeout(() => document.activeElement === document.body && !document.querySelector('[aria-modal="true"]') && next?.focus());
}

/** An update to a newer version, all the way. In Settings and under the button in the top bar. */
export function Updating({ version }: { version: string }) {
  const step = useUpdates((s) => (s.step?.version === version ? s.step : null));
  const way = useWay();
  const begin = useBegin(version);
  const [problem, setProblem] = useState<string | null>(null);
  // Said again when an export, an agent's turn or an import begins or ends.
  const waits = useEditor((s) => s.busyWith());
  const unsent = useEditor((s) => s.unsent());
  const chats = useEditor((s) => s.chatted());
  const download = (words: string, variant?: "primary") => (
    <Button
      variant={variant ?? "secondary"}
      onClick={() => {
        setProblem(null);
        void byHand(version).catch((e: Error) => setProblem(e.message));
      }}
    >
      {words}
    </Button>
  );
  const said = (words: string, alarm = false) => (
    <p role={alarm ? "alert" : "status"} className={alarm ? styles.problem : undefined}>
      {words}
    </p>
  );
  const restart = `Tomada closes, installs it and opens again. Your projects and settings stay.${chats ? " Your chats start anew." : ""}`;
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
        {/* The number is the bar's to tell: read out as it changes, it would never stop. */}
        <p>
          <span role="status">Downloading</span>
          <span aria-hidden>, {step.percent}%</span>
        </p>
        <progress className={styles.progress} aria-label={`Downloading Tomada ${version}`} max={100} value={step.percent} />
        <p>Then Tomada closes, installs it and opens again by itself, or asks you first if you go on working.{chats ? " Your chats start anew." : ""}</p>
        <Button onClick={dropUpdate}>Stop</Button>
      </>
    );
  if (step?.at === "installing") return said("Closing Tomada to install it…");
  if (step?.at === "ready")
    return (
      <>
        {step.trouble && said(TROUBLE[step.trouble], true)}
        {step.left && said(`Not installed yet. ${step.left}`, true)}
        {waits ? said(`Downloaded. ${waits}`) : !step.trouble && !step.left && said(`Downloaded. ${unsent ?? restart}`)}
        <div className={styles.acts}>
          <Button variant="primary" disabled={!!waits} onClick={() => void install(way)}>
            {step.trouble ? "Try again" : "Restart now"}
          </Button>
          <Button onClick={() => later(version)}>Not now</Button>
        </div>
        {step.trouble === "refused" && download("Download the installer")}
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
