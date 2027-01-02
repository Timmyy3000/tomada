import { useEffect, useState } from "react";
import { Check, ChevronDown, ChevronRight, CircleAlert, CircleStop, LoaderCircle, X } from "lucide-react";
import { ThinkingOrb } from "thinking-orbs";
import { Button } from "../../components/Button";
import type { AgentActivity, AgentStep, ChatMessage } from "../../domain/types";
import { providerOf, useEditor, useEditorApi } from "../../state/store";
import { formatCompact } from "../../domain/time";
import { Answer } from "./Answer";
import { readable } from "./markdown";
import { SandboxOffer } from "./ChatAccess";
import { Questions } from "./Questions";
import { useChanged } from "./changed";
import styles from "./AgentPanel.module.css";

/** Each step in the user's words, one sentence-case label per tool: Tomada's MCP tools and the providers' own. */
const STEP_LABEL: Record<string, string> = {
  project_create: "Create a project",
  project_status: "Read the project",
  project_replay: "Replay the project",
  upkeep: "Look after the project",
  project_watch: "Watch the project",
  project_unwatch: "Stop watching the project",
  timeline_inspect: "Read the timeline",
  timeline_diff: "Compare timeline versions",
  timeline_export: "Export the timeline",
  layer_inspect: "Inspect a layer",
  history_list: "Read the history",
  branch_create: "Make a new version",
  branch_title: "Rename a version",
  branch_to_main: "Make a version the main one",
  edit_apply: "Edit the timeline",
  edit_undo: "Undo an edit",
  edit_redo: "Redo an edit",
  asset_import: "Import media",
  media_import: "Import media",
  media_verify: "Check media",
  media_peaks: "Read audio levels",
  media_silences: "Find silences",
  media_beats: "Find beats",
  audio_measure: "Measure loudness",
  audio_prewarm: "Prepare audio",
  render_png: "Render a frame",
  render_sheet: "Render several frames",
  render_range: "Render a range",
  render_compare: "Compare renders",
  render_verify: "Check a render",
  render_audio: "Render audio",
  render_pcm_window: "Render audio",
  cache_status: "Check the cache",
  cache_clear: "Clear the cache",
  app_session: "Read the app session",
  effect_list: "Look through the effects",
  effect_read: "Read an effect",
  effect_create: "Write an effect",
  effect_test: "Try an effect",
  matte_make: "Cut out a person",
  shot_make: "Make a 3D shot",
  transcribe: "Listen to what is said",
  guide: "Read the guide",
  captions_make: "Make captions",
  speech_tighten: "Take out ums and pauses",
  // Claude Code's own, then Codex's.
  Read: "Read a file",
  Glob: "Find files",
  Grep: "Search files",
  Bash: "Run a command",
  PowerShell: "Run a command",
  Write: "Write a file",
  Edit: "Change a file",
  NotebookEdit: "Change a file",
  WebFetch: "Open a page",
  WebSearch: "Search the web",
  Task: "Ask a helper",
  Agent: "Ask a helper",
  Skill: "Use a skill",
  AskUserQuestion: "Ask you something",
  ToolSearch: "Look for a tool",
  TodoWrite: "Plan the work",
  shell: "Run a command",
  "file change": "Change files",
  "web search": "Search the web",
  "image view": "Look at a picture",
  "image generation": "Make a picture",
  helper: "Ask a helper",
};
/** Where the tool alone doesn't say what the call is for. */
const DOES_LABEL: Record<NonNullable<AgentStep["does"]>, string> = { list: "Find ums and pauses", take_out: "Cut out a stretch" };
/** Tools that only look. Any other may have changed something, also when it failed or was cut off. */
const LOOKS = new Set(
  "project_status project_watch project_unwatch timeline_inspect timeline_diff layer_inspect history_list media_verify media_peaks media_silences media_beats audio_measure audio_prewarm render_png render_sheet render_range render_compare render_verify render_audio render_pcm_window cache_status upkeep app_session guide transcribe Read Glob Grep WebFetch WebSearch ToolSearch TodoWrite".split(" "),
);
/** It only listed, or it is done: an edit it made would be counted. */
const cutNothing = (s: AgentStep) => s.does === "list" || (s.tool === "speech_tighten" && s.state === "done");
/** Whether asking the same again can't do something twice. */
export const changedNothing = (a: AgentActivity) => a.edits === 0 && a.steps.every((s) => (LOOKS.has(s.tool) || cutNothing(s)) && (!s.server || s.server === "tomada"));

/** A tool missing from the map: its own name, in sentence case. */
/** Codex names a page it opened only by its address, and as a search. */
const isPage = (s: AgentStep) => s.tool === "web search" && !!s.what && /^https?:\/\//.test(s.what);
const knownLabel = (s: AgentStep) => (s.does ? DOES_LABEL[s.does] : isPage(s) ? STEP_LABEL.WebFetch : STEP_LABEL[s.tool]);
const stepLabel = (s: AgentStep) => knownLabel(s) ?? (s.server && s.server !== "tomada" ? `Use ${s.tool} of ${s.server}` : s.tool.replace(/_/g, " ").replace(/^./, (c) => c.toUpperCase()));

/** The same step while it runs: "Render a frame" becomes "Rendering a frame", "Cut out a person" "Cutting out a person". */
const running = (label: string) => label.replace(/^(\w+)( .*)$/, (_, verb: string, rest: string) => `${verb.replace(/e$/, "").replace(/^(Cut|Run|Stop)$/, (v) => v + v.at(-1))}ing${rest}`);

/** What it is doing now: the running step, a question, or thinking. */
function workingLabel(a: AgentActivity, hasText: boolean): string {
  if (a.asks.some((q) => !q.answer)) return "Waiting for your answer";
  const step = a.steps.findLast((s) => s.state === "running");
  if (step) return knownLabel(step) ? running(stepLabel(step)) : stepLabel(step);
  return hasText ? "Writing" : "Thinking";
}

/** Tomada's tools answer an agent in JSON: a person reads the sentence in it. */
function said(error: string): string {
  try {
    const says = (JSON.parse(error) as { error?: { message?: unknown } } | null)?.error?.message;
    return typeof says === "string" && says ? says : error;
  } catch {
    return error;
  }
}

/** How long ago `since` was, by the second. */
function Elapsed({ since }: { since: number }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  return <span className={styles.time}>{formatCompact(Math.max(0, Math.floor((now - since) / 1000)), 1)}</span>;
}

/** "Animation effects" is off in Windows: the orb stands still. */
const fewerAnimations = () => !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

const count = (n: number) => (n === 1 ? "1 edit" : `${n} edits`);

/** Tools whose step says with what: a command, an address, a file. Its words are set as such. */
const CODE = new Set(["Bash", "PowerShell", "shell"]);

/** One step. What it was done with stands beside it; with that and what came out of it, whole, when it is opened. */
function Step({ step: s, waiting }: { step: AgentStep; waiting: boolean }) {
  const line = (
    <>
      <span className={styles.stepIcon}>
        {s.why ? <X size={14} aria-hidden /> : s.state === "failed" ? <CircleAlert size={14} aria-label="Failed" /> : s.state === "done" ? <Check size={13} aria-label="Done" /> : <LoaderCircle size={14} className={styles.spin} data-paused={waiting || undefined} aria-label="Running" />}
      </span>
      <span className={styles.stepName}>{stepLabel(s)}</span>
      {s.what && (
        <span className={styles.stepWhat} data-code={CODE.has(s.tool) || undefined} title={readable(s.what)}>
          {readable(s.what)}
        </span>
      )}
      {s.why && <span className={styles.stepWhy}>{s.why === "declined" ? "Not allowed" : "Stopped"}</span>}
      {s.at && <span className={styles.time}>{[s.at.stage, `${s.at.percent}%`].filter(Boolean).join(", ")}</span>}
      {s.error && !s.what && (
        <span className={styles.stepError} title={said(s.error)}>
          {said(s.error)}
        </span>
      )}
    </>
  );
  const result = s.output ?? (s.what && s.error ? said(s.error) : undefined);
  if (!s.what && !result)
    return (
      <li className={styles.step} data-state={s.state} data-why={s.why}>
        {line}
      </li>
    );
  return (
    <li>
      <details className={styles.opens}>
        <summary className={styles.step} data-state={s.state} data-why={s.why}>
          {line}
        </summary>
        <div className={styles.inside}>
          {s.what && <pre>{readable(s.what)}</pre>}
          {result && (
            <pre className={styles.result} tabIndex={0} aria-label="Result">
              {readable(result)}
            </pre>
          )}
          {!result && s.state !== "running" && <p>{s.why === "declined" ? "You didn’t allow it." : s.why ? "You stopped it." : "It gave nothing back."}</p>}
        </div>
      </details>
    </li>
  );
}

/** One agent turn: its text as it streams, its questions, and one line for what it does or did. Built only from real events. */
export function AgentTurn({ message, onRetry, onSignIn }: { message: ChatMessage & { activity: AgentActivity }; onRetry?: (() => void) | undefined; onSignIn?: (() => void) | undefined }) {
  const api = useEditorApi();
  const codex = useEditor((s) => providerOf(s.modelId) === "codex");
  const [open, setOpen] = useState(false);
  const a = message.activity;
  const working = a.status === "working";
  const waiting = a.asks.some((q) => !q.answer);
  const landed = a.status === "done" && a.edits > 0;
  const says = open && !waiting ? "Working" : workingLabel(a, message.text !== "");
  const again = useChanged(a);
  const now = waiting ? undefined : a.steps.findLast((s) => s.state === "running");
  const at = now?.at;
  const line = (
    <>
      {working ? <ThinkingOrb state="composing" size={20} paused={waiting || fewerAnimations()} aria-hidden /> : landed && <Check size={15} aria-hidden />}
      {working ? (
        <span role="status" className={styles.ellipsis}>
          <span key={says} className={styles.says}>
            {says}
          </span>
        </span>
      ) : (
        <span className={styles.ellipsis} onPointerEnter={landed ? again : undefined}>{landed ? `${count(a.edits)} on the timeline` : "Activity"}</span>
      )}
    </>
  );
  return (
    <article className={styles.agentTurn} aria-busy={working}>
      {message.own && <p className={styles.own}>Something it left running has ended, so it went on.</p>}
      {message.text.trim() && <Answer text={message.text.trimEnd()} live={working} />}
      {a.asks.map((q) => (
        <div key={q.id} className={styles.ask} data-answer={q.answer} role="group" aria-label={q.title}>
          {q.answer && (
            <span className={styles.askAnswer}>
              {q.answer === "declined" ? <X size={15} aria-hidden /> : <Check size={15} aria-hidden />}
              {(q.questions ? { allowed: "Answered", always: "Answered", declined: "Skipped" } : q.folder ? { allowed: "In use", always: "In use", declined: "Left out" } : { allowed: "Allowed", always: q.more?.for === "chat" ? "Allowed in this chat" : "Always allowed", declined: "Not allowed" })[q.answer]}
            </span>
          )}
          {q.questions && !q.answer ? (
            <Questions questions={q.questions} onAnswer={(answers) => api.getState().answerQuestions(q.id, answers)} onSkip={() => api.getState().answerAgent(q.id, "no")} />
          ) : (
            <p className={styles.askTitle}>{readable(q.title)}</p>
          )}
          {q.chose && <p className={styles.askDetail}>{Object.values(q.chose).map((c, i) => (q.questions?.[i]?.secret ? "(hidden)" : readable(c.join(", ")))).join("\n")}</p>}
          {/* Said by the agent, so nobody has checked it: what it really does stands below. */}
          {q.says && (
            <p className={styles.askSays}>
              {q.says.by} says: {readable(q.says.words)}
            </p>
          )}
          {/* Scrolls when it is long: what is asked about is never cut off without a word. */}
          {q.detail && (
            <p className={styles.askDetail} data-code={q.title === "Run a command" || undefined} tabIndex={0}>
              {readable(q.detail)}
            </p>
          )}
          {/* It can be much more than the one thing above. */}
          {!q.answer && q.more && (
            <p id={`${q.id}-more`} className={styles.askMore}>
              <strong>{q.more.for === "always" ? "Always allow" : "Allow in this chat"}</strong> is for {readable(q.more.what)}.
            </p>
          )}
          {!q.answer && !q.questions && (
            <div className={styles.askActions}>
              <Button variant="primary" onClick={() => api.getState().answerAgent(q.id, "once")}>
                {q.folder ? "Use it" : "Allow"}
              </Button>
              {q.more && (
                <Button aria-describedby={`${q.id}-more`} onClick={() => api.getState().answerAgent(q.id, "always")}>
                  {q.more.for === "always" ? "Always allow" : "Allow in this chat"}
                </Button>
              )}
              <Button variant="quiet" onClick={() => api.getState().answerAgent(q.id, "no")}>
                {q.folder ? "Leave it out" : "Don’t allow"}
              </Button>
            </div>
          )}
          {!q.answer && codex && q.title === "Run a command" && <SandboxOffer asked />}
        </div>
      ))}
      {a.steps.length > 0 ? (
        <details className={styles.activity} onToggle={(e) => setOpen(e.currentTarget.open)}>
          <summary className={styles.line}>
            {line}
            {open ? <ChevronDown size={14} className={styles.chevron} aria-hidden /> : <ChevronRight size={14} className={styles.chevron} aria-hidden />}
            {at && (
              <span className={styles.time} title={at.stage || undefined} aria-hidden>
                {at.percent}%
              </span>
            )}
            {working && <Elapsed since={message.at} />}
          </summary>
          <ul>
            {a.steps.map((s) => (
              <Step key={s.id} step={s} waiting={waiting} />
            ))}
          </ul>
        </details>
      ) : (
        (working || landed) && (
          // The question itself says that it waits; this only says so aloud.
          <div className={waiting ? "visually-hidden" : styles.line}>
            {line}
            {working && <Elapsed since={message.at} />}
          </div>
        )
      )}
      {/* What runs just now, without opening the list for it. */}
      {!open && now?.what && (
        <p className={styles.now} data-code={CODE.has(now.tool) || undefined} title={readable(now.what)}>
          {readable(now.what)}
        </p>
      )}
      {a.status === "failed" && (
        <TurnEnd failed onRetry={onRetry} onSignIn={onSignIn}>
          {["Couldn’t finish.", a.error, a.edits > 0 && kept(a.edits)].filter(Boolean).join(" ")}
        </TurnEnd>
      )}
      {a.status === "stopped" && <TurnEnd>{["You stopped it here.", a.edits > 0 && kept(a.edits)].filter(Boolean).join(" ")}</TurnEnd>}
    </article>
  );
}

const kept = (edits: number) => (edits === 1 ? "The edit it made is kept." : `The ${edits} edits it made are kept.`);

/** How a turn, or a request that didn't go out, ended early. */
export function TurnEnd({ failed = false, onRetry, onSignIn, children }: { failed?: boolean; onRetry?: (() => void) | undefined; onSignIn?: (() => void) | undefined; children: string }) {
  return (
    <div className={styles.turnEnd} role={failed ? "alert" : undefined} data-failed={failed || undefined}>
      {failed ? <CircleAlert size={15} aria-hidden /> : <CircleStop size={15} aria-hidden />}
      <span>{children}</span>
      {onSignIn && (
        <Button variant="primary" onClick={onSignIn}>
          Sign in
        </Button>
      )}
      {onRetry && <Button onClick={onRetry}>Try again</Button>}
    </div>
  );
}
