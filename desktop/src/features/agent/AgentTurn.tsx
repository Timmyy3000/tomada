import { Check, CircleAlert, CircleStop } from "lucide-react";
import { ThinkingOrb } from "thinking-orbs";
import { Button } from "../../components/Button";
import type { AgentActivity, AgentStep, ChatMessage } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import styles from "./AgentPanel.module.css";

/** What a step is doing, in the user's words. Tools Tomada doesn't know keep their own name. */
const STEP_LABEL: Record<string, string> = {
  edit_apply: "Editing the cut",
  edit_undo: "Undoing an edit",
  Read: "Reading a file",
  Glob: "Finding files",
  Grep: "Searching files",
  shell: "Running a command",
  "file change": "Changing files",
  "web search": "Searching the web",
};
const stepLabel = (s: AgentStep) => STEP_LABEL[s.tool] ?? s.tool.replace(/_/g, " ");

const reducedMotion = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

/** The operation label, separate from the orb's animation: the running step, a question, or the agent thinking. */
function workingLabel(a: AgentActivity, hasText: boolean): string {
  if (a.asks.some((q) => !q.answer)) return "Waiting for your answer";
  const running = a.steps.findLast((s) => s.state === "running");
  if (running) return stepLabel(running);
  return hasText ? "Writing" : "Thinking";
}

/** One agent turn: its state, its text as it streams, its questions and what it did. Built only from real events. */
export function AgentTurn({ message }: { message: ChatMessage & { activity: AgentActivity } }) {
  const api = useEditorApi();
  const a = message.activity;
  const waiting = a.asks.some((q) => !q.answer);
  return (
    <article className={styles.agentTurn} aria-busy={a.status === "working"}>
      {a.status === "working" && (
        <p className={styles.turnState} role="status">
          <ThinkingOrb state="composing" size={20} paused={waiting || reducedMotion()} aria-hidden />
          <span>{workingLabel(a, message.text !== "")}</span>
        </p>
      )}
      {message.text && <div className={styles.turnText}>{message.text}</div>}
      {a.asks.map((q) => (
        <div key={q.id} className={styles.ask} role="group" aria-label={q.title}>
          <p className={styles.askTitle}>{q.title}</p>
          {q.detail && <code className={styles.askDetail}>{q.detail}</code>}
          {q.answer ? (
            <span className={styles.askAnswer}>{q.answer === "allowed" ? "Allowed" : "Declined"}</span>
          ) : (
            <div className={styles.askActions}>
              <Button variant="primary" compact onClick={() => api.getState().answerAgent(q.id, true)}>
                Allow
              </Button>
              <Button compact onClick={() => api.getState().answerAgent(q.id, false)}>
                Decline
              </Button>
            </div>
          )}
        </div>
      ))}
      {a.status === "failed" && (
        <p className={styles.turnEnd} role="alert">
          <CircleAlert size={14} aria-hidden />
          <span>{a.error ? `Couldn't finish. ${a.error}` : "Couldn't finish."}</span>
        </p>
      )}
      {a.status === "stopped" && (
        <p className={styles.turnEnd}>
          <CircleStop size={14} aria-hidden />
          <span>Stopped</span>
        </p>
      )}
      {a.status === "done" && a.edits > 0 && (
        <p className={styles.turnEnd}>
          <Check size={14} aria-hidden />
          <span>{a.edits === 1 ? "1 edit on the timeline" : `${a.edits} edits on the timeline`}</span>
        </p>
      )}
      {a.steps.length > 0 && (
        <details className={styles.activity}>
          <summary>Activity</summary>
          <ul>
            {a.steps.map((s) => (
              <li key={s.id} className={styles.step} data-state={s.state}>
                {s.state === "failed" ? <CircleAlert size={12} aria-label="Failed" /> : s.state === "done" ? <Check size={12} aria-label="Done" /> : <span className={styles.stepDot} aria-label="Running" />}
                <span>{stepLabel(s)}</span>
                {s.error && <span className={styles.stepError}>{s.error}</span>}
              </li>
            ))}
          </ul>
        </details>
      )}
    </article>
  );
}
