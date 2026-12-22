import { Button } from "../../components/Button";
import { useEditorApi } from "../../state/store";
import { Blank } from "../media/library";
import styles from "./CaptionsPanel.module.css";

/** Text, until it has titles of its own to add: how to get one from the agent. */
export function TitlesPanel() {
  const api = useEditorApi();
  const ask = () => {
    const s = api.getState();
    s.setDockTab("agent");
    // Once the panel is on screen, where what is said can be typed. Nothing is written or sent for the person.
    setTimeout(() => document.querySelector<HTMLElement>('[data-testid="composer"] textarea')?.focus(), 0);
  };
  return (
    <div className={styles.body}>
      <Blank
        title="Ask for a title"
        actions={
          <Button variant="primary" onClick={ask}>
            Ask the agent
          </Button>
        }
      >
        <p>Say what it should read and how it should arrive. The agent adds it, and you can change it in Properties.</p>
      </Blank>
    </div>
  );
}
