import { create } from "zustand";
import type { Access } from "../../agent-host/events";

/*
 * What the user lets the chat do, kept on this computer: how much it does without asking, and by project folder what
 * they said "always" to and whether the folder's own settings are used. Tomada only keeps the answers: Claude Code gets
 * its rules back as its own (agent-host/claude.ts), and Codex keeps its own in the user's Codex settings.
 */

/** The answers for one project folder. */
export interface FolderRights {
  /** Claude Code's own rules, as it writes them: "Bash(git status)". */
  rules: string[];
  /** Whether what the folder brings is used, and which state of it that was said for (agent-host/folder.ts). */
  brings?: { mark: string; use: boolean };
}

interface ChatRights {
  access: Access;
  /** They read once what "Full access" means. */
  told: boolean;
  folders: Record<string, FolderRights>;
  /** Goes up when an answer is taken back: a session that has it is opened anew. */
  taken: number;
}

const KEY = "tomada.chatRights";

function remembered(): Pick<ChatRights, "access" | "told" | "folders"> {
  const none = { access: "ask" as const, told: false, folders: {} };
  try {
    const { access, told, folders } = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Record<string, unknown>;
    const kept: Record<string, FolderRights> = {};
    for (const [folder, r] of Object.entries((folders ?? {}) as Record<string, Partial<FolderRights> | null>)) {
      const rules = Array.isArray(r?.rules) ? r.rules.filter((x) => typeof x === "string") : [];
      const brings = r?.brings && typeof r.brings.mark === "string" ? { mark: r.brings.mark, use: r.brings.use === true } : undefined;
      if (rules.length || brings) kept[folder] = { rules, ...(brings ? { brings } : {}) };
    }
    return { access: access === "full" ? "full" : "ask", told: told === true, folders: kept };
  } catch {
    return none;
  }
}

export const useChatRights = create<ChatRights>()(() => ({ ...remembered(), taken: 0 }));
const { getState: get, setState: set } = useChatRights;

function change(next: Partial<ChatRights>): void {
  set(next);
  const { access, told, folders } = get();
  try {
    localStorage.setItem(KEY, JSON.stringify({ access, told, folders }));
  } catch {
    // Asked again next time.
  }
}

/** Another access holds from the next request on. Choosing "full" says that they read what it means. */
export const setAccess = (access: Access): void => change({ access, ...(access === "full" ? { told: true } : {}) });

export const rightsIn = (folder: string): FolderRights => get().folders[folder] ?? { rules: [] };

function changeFolder(folder: string, next: Partial<FolderRights>): void {
  change({ folders: { ...get().folders, [folder]: { ...rightsIn(folder), ...next } } });
}

export const addRules = (folder: string, rules: string[]): void => changeFolder(folder, { rules: [...new Set([...rightsIn(folder).rules, ...rules])] });

export const answerFolder = (folder: string, mark: string, use: boolean): void => changeFolder(folder, { brings: { mark, use } });

/** Takes one "always" back, or without a rule the answer about the folder's own settings: the chat asks again. */
export function takeBack(folder: string, rule?: string): void {
  const { rules, brings } = rightsIn(folder);
  const left: FolderRights = rule === undefined ? { rules } : { rules: rules.filter((r) => r !== rule), ...(brings ? { brings } : {}) };
  const { [folder]: _, ...others } = get().folders;
  change({ folders: left.rules.length || left.brings ? { ...others, [folder]: left } : others, taken: get().taken + 1 });
}
