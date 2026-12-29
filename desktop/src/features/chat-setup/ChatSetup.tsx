import { Fragment, useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Check, CircleAlert, Copy, ExternalLink } from "lucide-react";
import type { ChatProgram } from "../../adapter/client";
import { Button } from "../../components/Button";
import { DialogFrame } from "../../components/DialogFrame";
import { openPage, type Page } from "../../adapter/host/host";
import { COMPUTER, isMac } from "../../platform";
import { chatWorks, useEditor, useEditorApi, type AgentProviderId } from "../../state/store";
import { closeChatSetup, useChatSetup, type SetupFrom } from "./store";
import styles from "./ChatSetup.module.css";

/**
 * Setting up the chat: which of the two, its program, its sign-in. The person does each in a window of the system's own,
 * with one line to copy; here it is noticed when it's done. Nothing is installed or signed in by Tomada, and it hears
 * only whether it is (src-tauri/src/chat.rs).
 */
export function ChatSetupHost() {
  const from = useChatSetup((s) => s.from);
  return from ? <ChatSetup from={from} /> : null;
}

interface Maker {
  /** What people know it by, and its program. */
  name: string;
  program: string;
  by: string;
  known: string;
  needs: string;
  account: string;
  install: string;
  /** What it takes after its name to sign in. */
  signIn: string;
}
export const MAKERS: Record<AgentProviderId, Maker> = {
  claude: {
    name: "Claude",
    program: "Claude Code",
    by: "Anthropic",
    known: "by Anthropic",
    needs: "Needs a paid Claude plan, Pro or higher. Free isn’t enough.",
    account: "Claude",
    install: isMac ? "curl -fsSL https://claude.ai/install.sh | bash" : "irm https://claude.ai/install.ps1 | iex",
    signIn: "auth login",
  },
  codex: {
    name: "Codex",
    program: "Codex",
    by: "OpenAI",
    known: "by OpenAI, who make ChatGPT",
    needs: "Needs ChatGPT Plus or higher. A free account may work a little, or not.",
    account: "ChatGPT",
    install: isMac ? "curl -fsSL https://chatgpt.com/codex/install.sh | sh" : 'powershell -ExecutionPolicy ByPass -c "irm https://chatgpt.com/codex/install.ps1 | iex"',
    signIn: "login",
  },
};
const IDS = ["claude", "codex"] as const;

type Step = "choose" | "install" | "sign" | "done";
/** How soon it is looked at again (ms), and after how long without a result help is offered. */
const AGAIN_MS = 2000;
export const SLOW_MS = 120_000;
/** "Installed" stands this long before the next step. */
const SEEN_MS = 1200;

const TERMINAL = isMac ? "Terminal" : "PowerShell";
const ENTER = isMac ? "Return" : "Enter";

function ChatSetup({ from }: { from: SetupFrom }) {
  const api = useEditorApi();
  const programs = useEditor((s) => s.programs);
  const used = { claude: useEditor((s) => chatWorks(s, "claude")), codex: useEditor((s) => chatWorks(s, "codex")) };
  const [who, setWho] = useState<AgentProviderId>(() => {
    // With one that works, it's the other that there is something to do for.
    const works = IDS.filter((id) => used[id]);
    return from.provider ?? (works.length === 1 ? IDS.find((id) => !works.includes(id))! : "claude");
  });
  const [step, setStep] = useState<Step>(from.provider ? "sign" : "choose");
  const [found, setFound] = useState<Partial<Record<AgentProviderId, ChatProgram>>>({});
  /**
   * Signed in by its own word, and yet to be signed in to: refused, for the plan doesn't include it or the sign-in has
   * run out, or once more by choice. Nothing can be noticed then, so the person says when it's done.
   */
  const [refusal, setRefusal] = useState<{ who: AgentProviderId; why: "plan" | "stale" | "again" } | null>(from.provider && from.refused === "plan" ? { who: from.provider, why: "plan" } : null);
  const refused = refusal?.who === who ? refusal.why : null;
  // Refused, or marked so while its own word was yes: then a "yes" now is no news.
  const [doubt] = useState(() => {
    const { agentProviders, programs } = api.getState();
    const p = from.provider;
    return p && ((from.refused === "signIn" && programs[p]?.signedIn !== false) || (agentProviders[p].signedOut && programs[p]?.signedIn === true)) ? p : null;
  });
  const doubted = useRef(doubt);
  const [slow, setSlow] = useState(false);
  /** Those that weren't there and came while this was open: the window it was done in is still open, with its last words. */
  const missed = useRef(new Set<AgentProviderId>());
  const [fresh, setFresh] = useState<Partial<Record<AgentProviderId, true>>>({});
  const [problem, setProblem] = useState<string | null>(null);
  const maker = MAKERS[who];
  // Settings has looked already: until it's looked at here, that holds.
  const seen = { ...programs, ...found };
  const here = seen[who];
  const body = useRef<HTMLDivElement>(null);
  /** The chat uses it already. Not one that refused the person: its own word says yes all the same. */
  const works = (id: AgentProviderId) => used[id] && (refusal?.who !== id || refusal.why === "again");
  const working = IDS.filter(works);

  const look = useCallback(
    async (id: AgentProviderId) => {
      const now = await api.getState().lookAt(id);
      if (now) setFound((f) => ({ ...f, [id]: now }));
      if (now && !now.installed) missed.current.add(id);
      else if (now && missed.current.has(id)) setFresh((f) => ({ ...f, [id]: true }));
      return now;
    },
    [api],
  );
  // What is there already needs no doing: said at the choice, and passed over after it.
  useEffect(() => IDS.forEach((id) => void look(id)), [look]);

  /** The step this one leaves to do. */
  const next = (p: ChatProgram | undefined): Step => (!p?.installed ? "install" : p.signedIn && !refused ? "done" : "sign");
  const go = (to: Step) => {
    setSlow(false);
    if (to === "done") api.getState().chatIsReady(who);
    setStep(to);
  };
  const back = () => go("choose");
  /** Into the chat, where there is one: what was pressed to come here can be gone with the setup. */
  const finish = () => {
    closeChatSetup();
    setTimeout(() => {
      if (document.activeElement !== document.body) return;
      const over = [...document.querySelectorAll<HTMLElement>('[aria-modal="true"]')].at(-1);
      (over ?? document.querySelector<HTMLElement>('textarea[aria-label="Request"], #home-choose-files'))?.focus();
    });
  };
  /** The person says it's done: what they wrote is in the chat again, to send. */
  const trust = () => {
    api.getState().chatIsReady(who, refused === "again");
    finish();
  };
  const latest = useRef(go);
  latest.current = go;

  // Looks until the step is done, one look at a time: each starts the provider's own program.
  useEffect(() => {
    if (step !== "install" && step !== "sign") return;
    if (step === "sign" && refused) return;
    let over = false;
    let timer: ReturnType<typeof setTimeout>;
    const began = Date.now();
    const again = async () => {
      const p = await look(who);
      if (over) return;
      if (step === "sign" && p) {
        if (!p.installed) return latest.current("install");
        if (p.signedIn && doubted.current === who) return setRefusal({ who, why: "stale" });
        doubted.current = null;
      }
      if (step === "install" ? p?.installed : p?.signedIn) {
        const on = () => latest.current(next(p ?? undefined));
        if (step === "sign") return on();
        timer = setTimeout(on, SEEN_MS);
        return;
      }
      if (Date.now() - began > SLOW_MS) setSlow(true);
      timer = setTimeout(() => void again(), AGAIN_MS);
    };
    void again();
    return () => {
      over = true;
      clearTimeout(timer);
    };
  }, [step, who, refused, look]);

  // The step's own heading is where reading goes on.
  const first = useRef(true);
  useEffect(() => {
    if (first.current) return void (first.current = false);
    body.current?.querySelector<HTMLElement>("h3")?.focus();
  }, [step]);

  const page = (name: Page) => void openPage(name).then(() => setProblem(null), (e: Error) => setProblem(e.message));
  const link = (name: Page, text: string) => (
    <button type="button" className={styles.link} onClick={() => page(name)}>
      {text}
    </button>
  );

  const parts: Record<Step, { body: ReactNode; foot: ReactNode }> = {
    choose: {
      body: (
        <>
          <p className={styles.fine}>
            {working.length === 0
              ? "The chat works with one of these two. Both can edit your film, so take the one you have."
              : working.length === 1
                ? `The chat works with ${MAKERS[working[0]!].name}. Add the other one, or choose ${MAKERS[working[0]!].name} to sign in with another account.`
                : "The chat works with both. Choose one to sign in again, or with another account."}
          </p>
          <div role="radiogroup" aria-label="Which one" className={styles.choices}>
            {IDS.map((id) => (
              <label key={id} className={styles.choice}>
                <input type="radio" name="chat-with" checked={who === id} onChange={() => setWho(id)} />
                <span>
                  <strong>{MAKERS[id].name}</strong> <span className={styles.by}>{MAKERS[id].known}</span>
                  <span className={styles.needs}>{MAKERS[id].needs}</span>
                </span>
                {(works(id) || (seen[id]?.installed && refusal?.who !== id)) && <span className={styles.there}>{works(id) ? "Connected" : seen[id]?.signedIn ? "Ready" : `On this ${COMPUTER}`}</span>}
              </label>
            ))}
          </div>
          <p className={styles.fine}>You pay them, not Tomada. What you write in the chat goes to them, and so does what it looks at: pictures and words of your film, and files it reads.</p>
        </>
      ),
      foot: (
        <>
          <Button variant="quiet" className={styles.left} onClick={() => page(`${who}-plans`)}>
            See {MAKERS[who].by}’s plans <ExternalLink size={13} aria-hidden />
          </Button>
          <Button variant="quiet" onClick={closeChatSetup}>
            Cancel
          </Button>
          <Button
            variant="primary"
            onClick={() => {
              // On a key of their own, or an old one: what there is to do is what it is for anybody.
              if (!works(who) || here?.old || here?.signedIn === false) return go(next(here));
              setRefusal({ who, why: "again" });
              go("sign");
            }}
          >
            Continue
          </Button>
        </>
      ),
    },
    install: {
      body: (
        <>
          <h3 tabIndex={-1}>Install {maker.program}</h3>
          <p className={styles.fine}>It’s the program from {maker.by} that does the work. Tomada notices when it’s there.</p>
          <ol className={styles.todo}>
            <li>
              Copy this line. It’s {maker.by}’s own.
              <Line text={maker.install} />
            </li>
            <li>
              {isMac ? (
                <>
                  Press <kbd>⌘</kbd> <kbd>Space</kbd>, type <strong>Terminal</strong>, press <kbd>Return</kbd>. A window for typing opens.
                </>
              ) : (
                <>
                  Press the <kbd>⊞</kbd> key, type <strong>PowerShell</strong>, press <kbd>Enter</kbd>. A window for typing opens.
                </>
              )}
            </li>
            <li>
              Paste it there with <kbd>{isMac ? "⌘" : "Ctrl"}</kbd> <kbd>V</kbd> and press <kbd>{ENTER}</kbd>. It can stay quiet for a few minutes.
            </li>
          </ol>
          {here?.installed ? (
            <Now kind="ok">
              <strong>{maker.program} is installed.</strong>
            </Now>
          ) : slow ? (
            <Now kind="help">
              <strong>Not there yet.</strong> If {TERMINAL} still works, give it time. If it shows an error, close it and do the three steps again. {link(`${who}-help`, "Help with errors")}
            </Now>
          ) : (
            <Now kind="wait">Looking for {maker.program} on this {COMPUTER}…</Now>
          )}
        </>
      ),
      foot: (
        <Foot back={back}>
          <Button variant="primary" disabled={!here?.installed} onClick={() => go(next(here))}>
            Continue
          </Button>
        </Foot>
      ),
    },
    sign: {
      body: (
        <>
          <h3 tabIndex={-1}>{here?.old ? `Update ${maker.program}` : `Sign in to ${maker.account}${refused === "again" ? " again" : ""}`}</h3>
          <p className={styles.fine}>{here?.old ? "Yours is too old for this. One line brings it up to date, and then you sign in." : refused === "again" ? `You’re signed in. To use another account, or if ${maker.program} gives you trouble, do these two steps, then press Done.` : `You sign in with ${maker.by}, in your browser. Tomada never sees your password.`}</p>
          <ol className={styles.todo}>
            {fresh[who] && !here?.old && (
              <li>
                {who === "codex" ? (
                  <>
                    If the old window asks “Start Codex now?”, press <kbd>{ENTER}</kbd>. Then close it.
                  </>
                ) : (
                  "Once the old window is done, close it. If it says something about PATH, you can ignore that."
                )}
              </li>
            )}
            <li>
              Copy this line, open <strong>{TERMINAL}</strong> anew, and paste it there. Press <kbd>{ENTER}</kbd>.
              <Line text={`${here?.run ?? who} ${here?.old ? "update" : maker.signIn}`} />
            </li>
            <li>
              {here?.old ? "Wait until it’s done, then come back here." : "Your browser opens. Sign in there, then come back here."}
              {who === "claude" && !here?.old && ` ${TERMINAL} may say “Paste code here”. Do that only if the browser shows you a code.`}
            </li>
          </ol>
          {refused === "plan" ? (
            <Now kind="help">
              <strong>You’re signed in, but this account can’t use {maker.program}.</strong> It needs a paid plan. {link(`${who}-plans`, `See ${maker.by}’s plans`)}, or sign in with another account.
            </Now>
          ) : refused === "stale" ? (
            <Now kind="help">
              <strong>{maker.program} is signed in, but {maker.by} refused it.</strong> Sign in once more with the steps above, then press Done.
            </Now>
          ) : refused === "again" ? null : slow ? (
            <Now kind="help">
              <strong>Not signed in yet.</strong> If no browser opened, close {TERMINAL}, open it anew and paste the line again. {link(`${who}-help`, "Help with errors")}
            </Now>
          ) : (
            <Now kind="wait">{here?.old ? "Waiting for the new version…" : "Waiting for you to sign in…"}</Now>
          )}
          {(who === "codex" || here?.old) && !refused && (
            <p className={styles.own}>
              {here?.old ? "Does it work for you already? Then you can leave it." : "Does your Codex work with a key or gateway of your own? Then there’s nothing to sign in to."}{" "}
              <button type="button" className={styles.link} onClick={trust}>
                Use it as it is
              </button>
            </p>
          )}
        </>
      ),
      foot: (
        <Foot back={back}>
          {/* One that doesn't say whether it's signed in, too. */}
          {refused || (slow && here?.signedIn === null) ? (
            <Button variant="primary" onClick={trust}>
              Done
            </Button>
          ) : (
            <Button variant="primary" disabled>
              Continue
            </Button>
          )}
        </Foot>
      ),
    },
    done: {
      body: (
        <>
          <h3 tabIndex={-1}>The chat is ready</h3>
          <p className={styles.fine}>You’re signed in to {maker.account}. {api.getState().project ? "Say" : "Open a film and say"} what you want in your own words, like:</p>
          <ul className={styles.says}>
            {["Cut every pause longer than a second", "Make the title bigger", "What would you change in this film?"].map((t) => (
              <li key={t}>{t}</li>
            ))}
          </ul>
          <p className={styles.fine}>Undo takes back its edits to your film, but not what it does to other files.</p>
        </>
      ),
      foot: (
        <Button variant="primary" onClick={finish}>
          Done
        </Button>
      ),
    },
  };

  return (
    <DialogFrame title="Set up the chat" width={560} outsideCloses={false} onClose={finish} actions={parts[step].foot}>
      <div ref={body} className={styles.setup}>
        {step !== "done" && <Steps at={step} installed={!!here?.installed} />}
        {parts[step].body}
        {problem && (
          <p role="alert" className={styles.problem}>
            {problem}
          </p>
        )}
      </div>
    </DialogFrame>
  );
}

const STEPS = [
  ["choose", "Choose"],
  ["install", "Install"],
  ["sign", "Sign in"],
] as const;

function Steps({ at, installed }: { at: Step; installed: boolean }) {
  const now = STEPS.findIndex(([id]) => id === at);
  return (
    <ol className={styles.steps} aria-label="Steps">
      {STEPS.map(([id, name], i) => {
        const done = i < now || (id === "install" && at === "install" && installed);
        return (
          <Fragment key={id}>
            {i > 0 && <li className={styles.between} aria-hidden />}
            <li className={styles.step} data-state={done ? "done" : i === now ? "now" : undefined} aria-current={i === now ? "step" : undefined}>
              <span aria-hidden>{done ? <Check size={14} strokeWidth={2.6} /> : i + 1}</span>
              {name}
              {done && <span className="visually-hidden">, done</span>}
            </li>
          </Fragment>
        );
      })}
    </ol>
  );
}

/** A line to copy, whole also where it is wider than its place. */
function Line({ text }: { text: string }) {
  const [copied, setCopied] = useState<"yes" | "no" | null>(null);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(null), 2500);
    return () => clearTimeout(t);
  }, [copied]);
  return (
    <span className={styles.line}>
      <code className="selectable">{text}</code>
      <Button data-first onClick={() => void navigator.clipboard.writeText(text).then(() => setCopied("yes"), () => setCopied("no"))}>
        {copied === "yes" ? <Check size={14} aria-hidden /> : <Copy size={14} aria-hidden />}
        <span aria-live="polite">{copied === "yes" ? "Copied" : copied === "no" ? "Mark it and copy" : "Copy"}</span>
      </Button>
    </span>
  );
}

function Now({ kind, children }: { kind: "wait" | "ok" | "help"; children: ReactNode }) {
  return (
    <div className={styles.now} data-kind={kind} role="status">
      {kind === "wait" ? <span className={styles.spin} aria-hidden /> : kind === "ok" ? <Check size={16} aria-hidden /> : <CircleAlert size={16} aria-hidden />}
      <div>{children}</div>
    </div>
  );
}

function Foot({ back, children }: { back: () => void; children?: ReactNode }) {
  return (
    <>
      <Button variant="quiet" className={styles.left} onClick={back}>
        Back
      </Button>
      <Button variant="quiet" onClick={closeChatSetup}>
        Cancel
      </Button>
      {children}
    </>
  );
}
