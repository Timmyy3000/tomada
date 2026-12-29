import { useCallback, useState } from "react";
import { Hand, LockOpen, X } from "lucide-react";
import type { Access } from "../../../agent-host/events";
import { setAccess, takeBack, useChatRights } from "../../adapter/chatRights";
import { Button, IconButton } from "../../components/Button";
import { Menu, MenuItem } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { Tabs } from "../../components/Tabs";
import styles from "./ChatAccess.module.css";

const ACCESS: Record<Access, { label: string; says: string }> = {
  ask: { label: "Ask first", says: "The chat asks before it does something on your computer or opens a new website. It never asks to edit your film." },
  full: { label: "Full access", says: "The chat never asks." },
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

/** The last two parts of a path say which folder it is. */
const nameOf = (folder: string) => folder.split(/[\\/]/).filter(Boolean).slice(-2).join(" › ");

/** Settings > Chat: the same choice, and every answer that holds from now on, to be taken back. */
export function AccessSettings() {
  const folders = useChatRights((s) => s.folders);
  const kept = Object.entries(folders).sort(([a], [b]) => (a < b ? -1 : 1));
  return (
    <section className={styles.settings} aria-label="What the chat may do">
      <h3 className={styles.heading}>What the chat may do</h3>
      <Choices page />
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
      <p className={styles.note}>These are for Claude Code. Codex keeps what you always allow in its own settings, for all your work with it.</p>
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
