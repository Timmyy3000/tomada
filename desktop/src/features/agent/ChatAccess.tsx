import { useCallback, useEffect, useState } from "react";
import { Check, Hand, LockOpen, X } from "lucide-react";
import type { Access } from "../../../agent-host/events";
import { setAccess, takeBack, useChatRights } from "../../adapter/chatRights";
import { Button, IconButton } from "../../components/Button";
import { Menu, MenuItem } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { Tabs } from "../../components/Tabs";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./ChatAccess.module.css";

const ACCESS: Record<Access, { label: string; says: string }> = {
  ask: { label: "Ask first", says: "The chat works freely in this project’s folder. It asks before other commands, before it writes elsewhere, and before a new website." },
  full: { label: "Full access", says: "The chat never asks, except once about what a project’s folder brings along." },
};
/** Said once, before the first time. */
const MEANS =
  "The chat then runs commands, changes and deletes files anywhere on your computer, and goes online, without asking you. A web page or a file it reads could talk it into something you don’t want. You can change this back at any time.";

/** Both choices, and what the bolder one means before it is taken for the first time. */
function Choices({ onDone, page }: { onDone?: () => void; /** On a page of its own, not in a menu that opens. */ page?: true }) {
  const access = useChatRights((s) => s.access);
  const told = useChatRights((s) => s.told);
  const [asking, setAsking] = useState(false);
  const choose = (a: Access) => {
    if (a === "full" && !told) return setAsking(true);
    setAccess(a);
    setAsking(false);
    onDone?.();
  };
  if (asking)
    return (
      <div className={styles.means} role="group" aria-label="Give the chat full access">
        <p className={styles.title}>Give the chat full access?</p>
        <p>{MEANS}</p>
        <div className={styles.actions}>
          <Button
            variant="primary"
            onClick={() => {
              setAccess("full");
              setAsking(false);
              onDone?.();
            }}
          >
            Give full access
          </Button>
          <Button variant="quiet" autoFocus onClick={() => setAsking(false)}>
            Keep asking
          </Button>
        </div>
      </div>
    );
  if (page)
    return (
      <>
        <Tabs choice label="What the chat may do" className={styles.tabs} value={access} options={(["ask", "full"] as const).map((a) => ({ value: a, label: ACCESS[a].label }))} onChange={choose} />
        <p className={styles.note}>{ACCESS[access].says}</p>
      </>
    );
  return (
    <Menu label="What the chat may do">
      {(["ask", "full"] as const).map((a) => (
        <MenuItem key={a} radio checked={access === a} aria-label={`${ACCESS[a].label}. ${ACCESS[a].says}`} onClick={() => choose(a)}>
          <span className={styles.choice}>
            {ACCESS[a].label}
            <span className={styles.says}>{ACCESS[a].says}</span>
          </span>
        </MenuItem>
      ))}
    </Menu>
  );
}

/** In the message box, beside the model: how much the chat does without asking. */
export function AccessButton({ className }: { className?: string | undefined }) {
  const access = useChatRights((s) => s.access);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  const Icon = access === "full" ? LockOpen : Hand;
  return (
    <Popover
      open={open}
      onClose={close}
      label="What the chat may do"
      trigger={
        <button type="button" data-popover-trigger="" className={[className, styles.trigger].filter(Boolean).join(" ")} data-access={access} aria-haspopup="menu" aria-expanded={open} aria-label={`Access: ${ACCESS[access].label}`} title={`${ACCESS[access].label}: ${ACCESS[access].says}`} onClick={() => setOpen(!open)}>
          <Icon size={14} aria-hidden />
          <span className={styles.word}>{ACCESS[access].label}</span>
        </button>
      }
    >
      <div className={styles.box}>
        <Choices onDone={close} />
      </div>
    </Popover>
  );
}

/**
 * Codex on Windows asks before every command until its own sandbox is set up, which it does itself. Offered where that is
 * felt: at such a question, and in the settings.
 */
export function SandboxOffer({ asked }: { /** At a question: that one still has to be answered. */ asked?: true }) {
  const api = useEditorApi();
  const sandbox = useEditor((s) => s.codexSandbox);
  const [here, setHere] = useState(false);
  useEffect(() => void api.getState().lookAtSandbox(), [api]);
  if (!sandbox || sandbox.state === "none" || (sandbox.state === "ready" && !here)) return null;
  if (sandbox.state === "ready")
    return (
      <p className={styles.offer} role="status">
        <Check size={15} aria-hidden /> Codex’s sandbox is set up. It counts from your next request on.{asked && " This question still needs your answer."}
      </p>
    );
  const busy = sandbox.state === "settingUp";
  return (
    <div className={styles.offer} role="group" aria-label="Codex’s sandbox">
      <p>Codex asks before every command, because its sandbox isn’t set up on this computer. To set it up, Codex adds two Windows accounts in which its commands run shut in, and Windows asks you to allow that.</p>
      {sandbox.state === "failed" && (
        <p role="alert">
          That didn’t work. {sandbox.error} You can also run <code>codex</code> in a terminal, which offers the same.
        </p>
      )}
      <Button
        disabled={busy}
        onClick={() => {
          setHere(true);
          void api.getState().setUpSandbox();
        }}
      >
        {busy ? "Setting it up…" : sandbox.state === "failed" ? "Try again" : "Set up Codex’s sandbox"}
      </Button>
    </div>
  );
}

/** The last two parts of a path say which folder it is. */
const nameOf = (folder: string) => folder.split(/[\\/]/).filter(Boolean).slice(-2).join(" › ");

/** Settings > Chat: the same choice, and every answer that holds from now on, to be taken back. */
export function AccessSettings() {
  const folders = useChatRights((s) => s.folders);
  const access = useChatRights((s) => s.access);
  const codex = useEditor((s) => s.agentProviders.codex.connected && !!s.project);
  const kept = Object.entries(folders).sort(([a], [b]) => (a < b ? -1 : 1));
  return (
    <section className={styles.settings} aria-label="What the chat may do">
      <h3 className={styles.heading}>What the chat may do</h3>
      <Choices page />
      {codex && access === "ask" && <SandboxOffer />}
      {kept.length > 0 && (
        <>
          <h3 className={styles.heading}>What it no longer asks about</h3>
          {kept.map(([folder, { rules, brings }]) => (
            <div key={folder} className={styles.folder}>
              <p className={styles.where} title={folder}>
                {nameOf(folder)}
              </p>
              <ul aria-label={nameOf(folder)}>
                {brings && <Kept what={brings.use ? "Uses what this folder brings for the chat" : "Leaves out what this folder brings for the chat"} onRemove={() => takeBack(folder)} />}
                {rules.map((r) => (
                  <Kept key={r} code what={r} onRemove={() => takeBack(folder, r)} />
                ))}
              </ul>
            </div>
          ))}
        </>
      )}
      <p className={styles.note}>Codex keeps what you always allow in its own settings, for all your work with it.</p>
    </section>
  );
}

function Kept({ what, code, onRemove }: { what: string; code?: true; onRemove: () => void }) {
  return (
    <li className={styles.kept}>
      {code ? <code title={what}>{what}</code> : <span>{what}</span>}
      <IconButton label={`Ask again: ${what}`} title="Ask again" onClick={onRemove}>
        <X size={14} />
      </IconButton>
    </li>
  );
}
