import { Check, CircleAlert, CircleStop } from "lucide-react";
import { ThinkingOrb } from "thinking-orbs";
import { Button } from "../../components/Button";
import type { AgentActivity, AgentStep, ChatMessage } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import styles from "./AgentPanel.module.css";

/** Each step in the user's words, one sentence-case label per tool: Tomada's MCP tools and the providers' own. */
const STEP_LABEL: Record<string, string> = {
  project_create: "Create a project",
  project_status: "Read the project",
  project_replay: "Replay the project",
  project_watch: "Watch the project",
  project_unwatch: "Stop watching the project",
  timeline_inspect: "Read the timeline",
  timeline_diff: "Compare timeline versions",
  timeline_export: "Export the timeline",
  layer_inspect: "Inspect a layer",
  history_list: "Read the history",
  branch_create: "Create a branch",
  edit_apply: "Edit the timeline",
  edit_undo: "Undo an edit",
  edit_redo: "Redo an edit",
  asset_import: "Import media",
  media_import: "Import media",
  media_verify: "Check media",
  media_peaks: "Read audio levels",
  media_silences: "Find silences",
  audio_measure: "Measure loudness",
  audio_prewarm: "Prepare audio",
  render_png: "Render a frame",
  render_range: "Render a range",
  render_compare: "Compare renders",
  render_verify: "Check a render",
  render_audio: "Render audio",
  render_pcm_window: "Render audio",
  cache_status: "Check the cache",
  cache_clear: "Clear the cache",
  app_session: "Read the app session",
  Read: "Read a file",
  Glob: "Find files",
  Grep: "Search files",
  shell: "Run a command",
  "file change": "Change files",
  "web search": "Search the web",
};
/** A tool missing from the map: its own name, in sentence case. */
const stepLabel = (s: AgentStep) => STEP_LABEL[s.tool] ?? s.tool.replace(/_/g, " ").replace(/^./, (c) => c.toUpperCase());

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
      {message.text.trim() && <div className={styles.turnText}>{message.text.trimEnd()}</div>}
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
