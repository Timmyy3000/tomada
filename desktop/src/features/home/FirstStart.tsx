import type { ReactNode } from "react";
import { Clapperboard, Play } from "lucide-react";
import { Button } from "../../components/Button";
import picture from "../../../sample/picture.webp";
import { useEditor, useEditorApi } from "../../state/store";
import { openChatSetup } from "../chat-setup/store";
import styles from "./FirstStart.module.css";

/** Home's first button while there is no film. */
export const HOME_FIRST = "home-choose-files";

/** Home before anything was done in Tomada: what to do first. Dropping videos works here as on Home. */
export function FirstStart({ onChooseFiles, waiting }: { onChooseFiles: () => void; waiting: { inert: boolean; "data-busy": string | undefined } }) {
  const api = useEditorApi();
  const sample = useEditor((s) => s.openSample);
  return (
    <section className={styles.first} aria-labelledby="first-heading" {...waiting}>
      <h1 id="first-heading">What would you like to do first?</h1>
      <p>Cut your videos by hand, or say what you want and the chat does it.</p>
      <ul className={styles.cards}>
        {sample && (
          <Card
            wide
            art={<img src={picture} alt="" />}
            title="Try the sample film"
            action={
              <Button variant="primary" onClick={() => void sample()}>
                <Play size={15} aria-hidden />
                Open the sample film
              </Button>
            }
          >
            Half a minute long, with four things to try. You can start right away.
          </Card>
        )}
        <Card art={<Clapperboard size={40} strokeWidth={1.3} aria-hidden />} title="Start with your videos" action={<Button onClick={onChooseFiles}>Choose files</Button>}>
          Drop them anywhere here. Several become one film, ready to cut.
        </Card>
        <Card art={<span className={styles.say}>Cut the pauses and add captions</span>} title="Set up the chat" action={<Button onClick={() => openChatSetup()}>Set up</Button>}>
          Say what to change, in your own words. You need a Claude or ChatGPT account.
        </Card>
      </ul>
      <Button
        variant="quiet"
        onClick={() => {
          api.getState().skipFirstStart();
          // This is gone then: the keyboard goes on with Home's first button.
          setTimeout(() => document.getElementById(HOME_FIRST)?.focus());
        }}
      >
        Skip
      </Button>
    </section>
  );
}

function Card({ art, title, action, wide, children }: { art: ReactNode; title: string; action: ReactNode; wide?: boolean; children: string }) {
  return (
    <li className={styles.card} data-wide={wide || undefined}>
      <div className={styles.art}>{art}</div>
      <div className={styles.words}>
        <h2>{title}</h2>
        <p>{children}</p>
        {action}
      </div>
    </li>
  );
}
