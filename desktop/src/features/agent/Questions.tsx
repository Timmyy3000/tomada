import { useId, useState } from "react";
import type { Answers, Question } from "../../../agent-host/events";
import { Button } from "../../components/Button";
import { TextField } from "../../components/TextField";
import { readable } from "./markdown";
import styles from "./Questions.module.css";

/** Questions the agent asks with choices. Something else can always be written instead, or beside them where several can be chosen. */
export function Questions({ questions, onAnswer, onSkip }: { questions: Question[]; onAnswer: (answers: Answers) => void; onSkip: () => void }) {
  const base = useId();
  const [chosen, setChosen] = useState<Answers>({});
  const [written, setWritten] = useState<Record<string, string>>({});
  const answerOf = (q: Question) => [...(chosen[q.id] ?? []), ...(written[q.id]?.trim() ? [written[q.id]!.trim()] : [])];
  const choose = (q: Question, label: string) => {
    const now = chosen[q.id] ?? [];
    setChosen({ ...chosen, [q.id]: q.several ? (now.includes(label) ? now.filter((l) => l !== label) : [...now, label]) : [label] });
    if (!q.several) setWritten({ ...written, [q.id]: "" });
  };
  const write = (q: Question, text: string) => {
    setWritten({ ...written, [q.id]: text });
    if (!q.several && text) setChosen({ ...chosen, [q.id]: [] });
  };
  const all = questions.every((q) => answerOf(q).length);
  const send = () => all && onAnswer(Object.fromEntries(questions.map((q) => [q.id, answerOf(q)])));
  return (
    <form
      data-own-space
      className={styles.questions}
      onSubmit={(e) => {
        e.preventDefault();
        send();
      }}
    >
      {questions.map((q, i) => (
        <fieldset key={q.id} className={styles.question}>
          <legend className={styles.words}>{readable(q.question)}</legend>
          {q.options.map((o, n) => (
            <label key={o.label} className={styles.option}>
              <input type={q.several ? "checkbox" : "radio"} name={`${base}-${i}`} checked={(chosen[q.id] ?? []).includes(o.label)} onChange={() => choose(q, o.label)} aria-describedby={o.description ? `${base}-${i}-${n}` : undefined} aria-label={readable(o.label)} />
              <span className={styles.optionText}>
                {readable(o.label)}
                {o.description && (
                  <span id={`${base}-${i}-${n}`} className={styles.says}>
                    {readable(o.description)}
                  </span>
                )}
              </span>
            </label>
          ))}
          <TextField className={styles.field} label={q.options.length ? `Something else: ${readable(q.question)}` : readable(q.question)} placeholder={q.options.length ? "Something else" : "Your answer"} type={q.secret ? "password" : "text"} autoComplete="off" value={written[q.id] ?? ""} onChange={(e) => write(q, e.target.value)} />
        </fieldset>
      ))}
      <div className={styles.actions}>
        <Button type="submit" variant="primary" disabled={!all}>
          Answer
        </Button>
        <Button type="button" variant="quiet" onClick={onSkip}>
          Skip
        </Button>
      </div>
    </form>
  );
}
