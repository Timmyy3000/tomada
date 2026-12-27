import { useRef, useState, type KeyboardEvent } from "react";
import { Check, ChevronDown, Pencil, Plus, Star } from "lucide-react";
import { Button, IconButton } from "../components/Button";
import { DialogFrame } from "../components/DialogFrame";
import { Menu, MenuItem, MenuSeparator } from "../components/Menu";
import { Popover } from "../components/Popover";
import { TextField } from "../components/TextField";
import { whoName } from "../domain/history";
import { MAIN, nextTitle, TITLE_MOST, titleOf, versionOf, type FilmVersion } from "../domain/versions";
import { relativeDay } from "../features/home/homeLogic";
import { useEditor, useEditorApi } from "../state/store";
import styles from "./VersionMenu.module.css";

/** "Just now", "12 min ago", "Today, 14:02", "3 days ago". */
export function lastChange(at: number, now = Date.now()): string {
  const min = Math.floor((now - at) / 60_000);
  if (min < 1) return "Just now";
  if (min < 60) return `${min} min ago`;
  const day = relativeDay(at, now);
  return day === "Today" || day === "Yesterday" ? `${day}, ${new Date(at).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" })}` : day;
}
const said = (v: FilmVersion) => (v.at === undefined ? "" : `${v.fresh ? "Made " : ""}${v.fresh ? lastChange(v.at).replace(/^[A-Z]/, (c) => c.toLowerCase()) : lastChange(v.at)} · ${whoName(v)}`);

/** Typing a version's name, in the menu's own place. */
function Naming({ label, start, done, busy, onDone, onCancel }: { label: string; start: string; done: string; busy: string | null; onDone: (title: string) => Promise<string | null>; onCancel: () => void }) {
  const [text, setText] = useState(start);
  const [why, setWhy] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const title = text.replace(/\s+/g, " ").trim();
  const save = async () => {
    if (!title || saving) return;
    setSaving(true);
    const no = await onDone(title);
    setSaving(false);
    if (no) setWhy(no);
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Enter") {
      e.preventDefault();
      void save();
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onCancel();
    }
  };
  return (
    <div className={styles.naming}>
      <p className={styles.label} aria-hidden>
        {label}
      </p>
      <TextField className={styles.field} label={label} value={text} maxLength={TITLE_MOST} autoFocus onFocus={(e) => e.currentTarget.select()} onChange={(e) => (setText(e.target.value), setWhy(null))} onKeyDown={onKeyDown} why={why ?? undefined} disabled={saving} />
      <div className={styles.buttons}>
        <Button onClick={onCancel}>Cancel</Button>
        <Button variant="primary" disabled={!title || saving} onClick={() => void save()}>
          {saving && busy ? busy : done}
        </Button>
      </div>
    </div>
  );
}

/** Which version of the film is open, and all of them to choose from (domain/versions.ts). */
export function VersionMenu() {
  const api = useEditorApi();
  const id = useEditor((s) => s.project?.id ?? "");
  const versions = useEditor((s) => s.versions);
  const news = useEditor((s) => s.newsIn);
  const canMake = useEditor((s) => s.client.createVersion !== undefined);
  const [open, setOpen] = useState(false);
  /** What is typed in the menu: a new version's name, or another one for the version named. */
  const [naming, setNaming] = useState<{ of: string | null } | null>(null);
  const [asking, setAsking] = useState(false);
  const opening = useRef(false);
  if (!canMake || !versions.length) return null;
  const now = versionOf(id);
  const title = titleOf(now, versions.find((v) => v.name === now)?.title);
  const elsewhere = Object.keys(news).filter((n) => n !== now);
  const mark = (v: FilmVersion) => (v.name === now ? undefined : { new: "New", changed: "Changed" }[news[v.name]!]);
  const close = () => {
    setOpen(false);
    setNaming(null);
  };
  const choose = async (name: string) => {
    if (opening.current) return;
    opening.current = true;
    close();
    await api.getState().openVersion(name);
    opening.current = false;
  };
  return (
    <>
      <span className={styles.slash} aria-hidden>
        /
      </span>
      <Popover
        open={open}
        onClose={close}
        placement="below"
        label="Versions"
        trigger={
          <button type="button" data-popover-trigger aria-haspopup="menu" aria-expanded={open} aria-label={`Version: ${title}${elsewhere.length ? ". Something is new in another version" : ""}`} title={`${title}: the version that is open`} data-main={now === MAIN || undefined} className={styles.trigger} onClick={() => (open ? close() : setOpen(true))}>
            <span className={styles.name}>{title}</span>
            <ChevronDown size={14} aria-hidden className={styles.chevron} />
            {elsewhere.length > 0 && <span className={styles.dot} aria-hidden />}
          </button>
        }
      >
        {naming ? (
          naming.of === null ? (
            <Naming
              label="Name of the new version"
              start={nextTitle(versions)}
              done="Make version"
              busy="Making…"
              onCancel={() => setNaming(null)}
              onDone={async (t) => {
                const no = await api.getState().newVersion(t);
                if (!no) close();
                return no;
              }}
            />
          ) : (
            <Naming
              label="Name of the version"
              start={titleOf(naming.of, versions.find((v) => v.name === naming.of)?.title)}
              done="Rename"
              busy={null}
              onCancel={() => setNaming(null)}
              onDone={async (t) => {
                const no = await api.getState().renameVersion(naming.of!, t);
                if (!no) setNaming(null);
                return no;
              }}
            />
          )
        ) : (
          <Menu label="Versions" className={styles.menu}>
            <div className={styles.list}>
              {versions.map((v) => (
                <div key={v.name} role="none" className={styles.row} data-open={v.name === now || undefined}>
                  <button type="button" role="menuitemradio" aria-checked={v.name === now} aria-label={[v.title, said(v), mark(v)].filter(Boolean).join(", ")} className={styles.version} onClick={() => void choose(v.name)}>
                    <span className={styles.check}>{v.name === now && <Check size={16} aria-hidden />}</span>
                    <span className={styles.words}>
                      <span className={styles.title}>
                        {v.title}
                        {mark(v) && <span className={styles.new}>{mark(v)}</span>}
                      </span>
                      <span className={styles.last}>{said(v) || "Nothing changed yet"}</span>
                    </span>
                  </button>
                  <IconButton role="menuitem" label={`Rename ${v.title}`} className={styles.rename} onClick={() => setNaming({ of: v.name })}>
                    <Pencil size={14} />
                  </IconButton>
                </div>
              ))}
            </div>
            <MenuSeparator />
            <MenuItem icon={<Plus size={16} />} onClick={() => setNaming({ of: null })}>
              New version from this one
            </MenuItem>
            {now !== MAIN && (
              <MenuItem
                icon={<Star size={16} />}
                onClick={() => {
                  setAsking(true);
                  close();
                }}
              >
                Use as the main version
              </MenuItem>
            )}
          </Menu>
        )}
      </Popover>
      {asking && (
        <DialogFrame
          alert
          title={`Use “${title}” as the main version?`}
          width={440}
          onClose={() => setAsking(false)}
          actions={
            <>
              <Button onClick={() => setAsking(false)}>Cancel</Button>
              <Button
                variant="primary"
                data-first
                onClick={() => {
                  setAsking(false);
                  void api.getState().useAsMain();
                }}
              >
                Use as the main version
              </Button>
            </>
          }
        >
          <p className={styles.says}>The main version becomes like this one, and “{title}” stays as well. How the main version is now stays in its History, and one Undo brings it back. Tomada 0.9.3 and older can’t open the project after this.</p>
        </DialogFrame>
      )}
    </>
  );
}
