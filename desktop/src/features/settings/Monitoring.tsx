import { useEffect, useState } from "react";
import { usage, usageDone, type Usage, type UsagePart } from "../../adapter/host/host";
import styles from "./Monitoring.module.css";

/** Once a second, for the last minute. */
const EVERY = 1000;
const KEPT = 60;

const PARTS: [UsagePart, string][] = [
  ["window", "Window"],
  ["engine", "Engine"],
  ["video", "Reading and writing video"],
  ["agent", "Chat"],
];

const APART = "Claude Code and Codex are programs of their own and aren’t counted.";

const percent = (n: number) => (n > 0 && n < 1 ? "Under 1%" : `${Math.round(n)}%`);
export const memory = (bytes: number) => (bytes < 1 << 30 ? `${Math.round(bytes / (1 << 20))} MB` : `${(bytes / (1 << 30)).toFixed(1)} GB`);

/** A card Tomada draws with: Windows gives every program a little of each. */
const inUse = (minute: Usage[], id: string) => minute.some((u) => u.cards?.some((c) => c.id === id && (c.load >= 1 || c.memory >= 50 << 20)));

/** What Tomada uses of this computer. It is read only while this page is there. */
export function Monitoring() {
  const [minute, setMinute] = useState<Usage[]>([]);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let timer: number | undefined;
    let here = true;
    let seen = true;
    const read = async () => {
      const now = document.hidden ? null : await usage().catch(() => "no" as const);
      if (!here) return usageDone();
      if (now === null) {
        // Out of sight. What was read is of another minute when it comes back.
        if (seen) void usageDone();
        setMinute([]);
      } else if (now !== "no") setMinute((was) => [...was, now].slice(-KEPT));
      setFailed(now === "no");
      seen = now !== null;
      // After the answer, so that a slow one is never asked for twice.
      timer = window.setTimeout(() => void read(), EVERY);
    };
    void read();
    return () => {
      here = false;
      window.clearTimeout(timer);
      void usageDone();
    };
  }, []);

  const now = minute.at(-1);
  if (!now) return <p className={styles.lead}>{failed ? "Windows didn’t say what Tomada uses. Trying again." : "Looking…"}</p>;
  const all = (of: "processor" | "memory") => (u: Usage) => Object.values(u.parts).reduce((sum, p) => sum + p[of], 0);
  const cards = now.cards?.filter((c) => inUse(minute, c.id));
  const card = (id: string) => (u: Usage) => u.cards?.find((c) => c.id === id);
  return (
    <>
      <p className={styles.lead}>Over the last minute</p>
      {failed && (
        <p role="status" className={styles.old}>
          Windows has stopped saying what Tomada uses. These numbers are from before. Trying again.
        </p>
      )}
      <div>
        <Meter label="Processor" says={percent(all("processor")(now))} of="of this computer" minute={minute.map((u) => all("processor")(u) / 100)} />
        <Meter label="Memory" says={memory(all("memory")(now))} of={`of ${memory(now.memory)}`} minute={minute.map((u) => all("memory")(u) / u.memory)} />
        {cards?.map((c) => (
          <Meter key={c.id} label="Graphics card" name={c.name} says={percent(c.load)} of="of its work" minute={minute.map((u) => (card(c.id)(u)?.load ?? 0) / 100)} />
        ))}
        {cards?.map((c) => (
          <Meter
            key={c.id}
            label="Graphics memory"
            name={cards!.length > 1 ? c.name : undefined}
            says={memory(c.memory)}
            of={c.of === null ? "of the computer’s memory" : `of ${memory(c.of)}`}
            minute={minute.map((u) => (card(c.id)(u)?.memory ?? 0) / (c.of ?? u.memory))}
          />
        ))}
      </div>
      {!cards ? <p className={styles.lead}>Windows doesn’t say what programs use of the graphics card here.</p> : !cards.length && <p className={styles.lead}>Tomada isn’t using the graphics card.</p>}
      <table className={styles.parts}>
        <thead>
          <tr>
            <th scope="col">Part of Tomada</th>
            <th scope="col">Processor</th>
            <th scope="col">Memory</th>
            <th scope="col">Graphics card</th>
          </tr>
        </thead>
        <tbody>
          {PARTS.map(([id, label]) => {
            const p = now.parts[id];
            return (
              p && (
                <tr key={id}>
                  <th scope="row" {...(id === "agent" ? { title: APART, "aria-description": APART } : {})}>
                    {label}
                  </th>
                  <td>{percent(p.processor)}</td>
                  <td>{memory(p.memory)}</td>
                  <td>{p.card === null ? <span title="Windows doesn’t say">–</span> : percent(p.card)}</td>
                </tr>
              )
            );
          })}
        </tbody>
      </table>
    </>
  );
}

/** One thing used: how much now, and a line of the last minute, whose newest end is at the right. `minute`: from 0 to 1. */
function Meter({ label, name, says, of, minute }: { label: string; name?: string | undefined; says: string; of: string; minute: number[] }) {
  const from = KEPT - minute.length;
  const points = minute.map((v, i) => `${from + i} ${(39 - Math.min(1, v) * 36).toFixed(2)}`);
  return (
    <div className={styles.meter}>
      <div>
        <span className={styles.label} title={name}>
          {label}
          {name && `, ${name}`}
        </span>
        <span className={styles.says}>
          <b>{says}</b> {of}
        </span>
      </div>
      <svg viewBox={`0 0 ${KEPT - 1} 40`} preserveAspectRatio="none" aria-hidden>
        <path className={styles.under} d={`M${from} 40L${points.join("L")}L${KEPT - 1} 40z`} />
        <path className={styles.line} d={`M${points.join("L")}`} />
      </svg>
    </div>
  );
}
