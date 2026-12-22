import type { Nodes, Root } from "mdast";
import { fromMarkdown } from "mdast-util-from-markdown";
import { gfmStrikethroughFromMarkdown } from "mdast-util-gfm-strikethrough";
import { gfmTableFromMarkdown } from "mdast-util-gfm-table";
import { gfmStrikethrough } from "micromark-extension-gfm-strikethrough";
import { gfmTable } from "micromark-extension-gfm-table";

/*
 * An agent's answer, cut into blocks and read as Markdown into plain data. What the agent writes can come from any file
 * it read, so nothing here may take long or hide something: a block beyond the limits below is shown as it was typed.
 */

export type Piece = { kind: "markdown" | "plain"; text: string } | { kind: "code"; info: string; text: string };

/**
 * The reader takes the square of these in the worst case, so they are per block; `work` is the signs and lines of a
 * whole answer that are still read. A report of twenty pages stays below.
 */
const MOST = { length: 16_000, lines: 400, signs: 400, pieces: 600, work: 4000 };
/** Quotes and points in one another on one line. */
const DEEP = /^(?:[ \t]*(?:[-+*>]|\d{1,9}[.)])){12}/m;
const SIGNS = /[*_~[\]<>&`\\]/g;

/** Characters that turn the direction of the text around them, and can make a name or an address read as another. */
export const readable = (text: string) => text.replace(/[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/g, "");

// Not ".": it stops at U+2028, and the signs before it would be tried in every length.
/** Characters that take no room, and can part a name so that it no longer looks like one. Not for running text: some join letters and emoji. */
const INVISIBLE = /[\u00AD\u034F\u115F\u1160\u17B4\u17B5\u180B-\u180F\u200B-\u200D\u2060-\u206F\u3164\uFE00-\uFE0F\uFEFF\uFFA0\u{E0000}-\u{E0FFF}]/gu;
export const visible = (text: string) => readable(text).replace(INVISIBLE, "");

const FENCE = /^ {0,3}(`{3,}|~{3,})([^]*)$/;
const ITEM = /^ {0,3}(?:[-+*]|\d{1,9}[.)])(?:\s|$)/;

/** Cut where an empty line ends a block, so that only the last one is read again while the answer grows. */
export function pieces(text: string): Piece[] {
  const out: Piece[] = [];
  let block: string[] = [];
  let gap = false;
  let work = 0;
  const end = () => {
    const t = block.join("\n").trimEnd();
    block = [];
    gap = false;
    if (!t) return;
    // A table has many bars, and they cost less than the others.
    const signs = (t.match(SIGNS)?.length ?? 0) + Math.ceil((t.match(/\|/g)?.length ?? 0) / 4);
    const rows = t.match(/\n/g)?.length ?? 0;
    const plain = t.length > MOST.length || signs > MOST.signs || rows > MOST.lines || work + signs + rows > MOST.work || DEEP.test(t);
    if (!plain) work += signs + rows;
    out.push({ kind: plain ? "plain" : "markdown", text: t });
  };
  const lines = readable(text).replace(/\r\n?/g, "\n").split("\n");
  for (let i = 0; i < lines.length; i++) {
    if (out.length >= MOST.pieces) {
      out.push({ kind: "plain", text: [...block, ...lines.slice(i)].join("\n") });
      return out;
    }
    const line = lines[i]!;
    if (!line.trim()) {
      gap = block.length > 0;
      if (gap) block.push("");
      continue;
    }
    // Under a point, indented lines and more points still belong to it.
    if (gap && !/^\s/.test(line) && !(ITEM.test(line) && ITEM.test(block[0]!))) end();
    gap = false;
    const fence = FENCE.exec(line);
    // A code block on its own is taken as it is; one inside a point is left to the reader. Backticks can't follow backticks.
    if (fence && !(fence[1]![0] === "`" && fence[2]!.includes("`")) && !(block.length > 0 && ITEM.test(block[0]!) && line.startsWith(" "))) {
      end();
      const mark = fence[1]!;
      const by = line.length - line.trimStart().length;
      const code: string[] = [];
      for (i++; i < lines.length; i++) {
        const l = lines[i]!;
        const t = l.trim();
        if (t.length >= mark.length && t[0] === mark[0] && t === mark[0]!.repeat(t.length) && !l.startsWith("    ")) break;
        code.push(by ? l.replace(new RegExp(`^ {1,${by}}`), "") : l);
      }
      out.push({ kind: "code", info: fence[2]!.trim(), text: code.join("\n") });
      continue;
    }
    block.push(line);
  }
  end();
  return out;
}

const EXTENSIONS = {
  extensions: [
    gfmTable(),
    gfmStrikethrough({ singleTilde: false }),
    // HTML and definitions stay the text they are, and "---" under a line is a rule, not a heading.
    { disable: { null: ["htmlFlow", "htmlText", "definition", "setextUnderline"] } },
  ],
  mdastExtensions: [gfmTableFromMarkdown(), gfmStrikethroughFromMarkdown()],
};
export const read = (text: string): Root => fromMarkdown(text, EXTENSIONS);

/** What was typed for this part of the block. */
export const typed = (source: string, node: Nodes) => source.slice(node.position?.start.offset, node.position?.end.offset);

export type Address = { href: string; /** Whose it is, where it really leads. */ owner: string };
/** The address as a link may carry it: web and mail only. */
export function address(url: string): Address | null {
  if (!URL.canParse(url)) return null;
  const u = new URL(url);
  if (u.protocol === "http:" || u.protocol === "https:") return { href: u.href, owner: u.host };
  // Only whom it goes to: what follows can add others, or words, that nobody sees.
  return u.protocol === "mailto:" && u.pathname ? { href: u.pathname, owner: u.pathname } : null;
}

/** Whether a link's words name a place that isn't where it leads: "bank.com" on a link to somewhere else. */
export function misleads(label: string, owner: string): boolean {
  const own = owner.toLowerCase().replace(/^www\./, "");
  const said = visible(label).normalize("NFKC").replace(/\u3002/g, ".").trim().toLowerCase();
  if (/^https?:\/\//.test(said) && (!URL.canParse(said) || new URL(said).host.replace(/^www\./, "") !== own)) return true;
  return said
    .replace(/https?:\/\//g, " ")
    .split(/[^\p{L}\p{N}.:@-]+/u)
    .map((w) => w.replace(/^www\.|[.:]+$/g, ""))
    .some((w) => (/\.\p{L}[\p{L}\p{N}-]+(?::\d+)?$/u.test(w) || /^(?:localhost|\d{1,3}(?:\.\d{1,3}){3})(?::\d+)?$/.test(w)) && w !== own);
}

/** Text with the web addresses in it told apart: every second part is one. */
export function withAddresses(text: string): string[] {
  const parts = text.split(/(https?:\/\/[^\s<>"]+)/);
  for (let i = 1; i < parts.length; i += 2) {
    const all = parts[i]!;
    let to = all.length;
    let open = 0;
    for (const c of all) open += c === "(" ? 1 : c === ")" ? -1 : 0;
    // The sentence's own signs aren't part of it, nor is a bracket that was opened before it.
    for (; to > 0; to--) {
      const c = all[to - 1]!;
      if (c === ")" && open < 0) open++;
      else if (!".,;:!?'*_]”’".includes(c)) break;
    }
    parts[i] = all.slice(0, to);
    parts[i + 1] = all.slice(to) + parts[i + 1]!;
  }
  return parts;
}

const ESCAPED = /\\([!-/:-@[-`{-~])/g;
/** A backslash before a sign hides itself, but not in a Windows path: C:\Users\me\_raw. `source` is what was typed for `value`. */
export function withPaths(value: string, source: string): string {
  if (!/[A-Za-z]:\\/.test(source) || source.replace(ESCAPED, "$1") !== value) return value;
  return source.replace(/([A-Za-z]:\\\S*)|\\([!-/:-@[-`{-~])/g, (_, path?: string, sign?: string) => path ?? sign ?? "");
}

/** While an answer is being written, a bold start that has no end yet shows as bold, not as its signs. */
export function closeOpen(text: string): string {
  if ((text.match(/^[ \t]*(?:`{3}|~{3})/gm)?.length ?? 0) % 2 === 1) return text; // inside code
  const line = text.slice(text.lastIndexOf("\n") + 1);
  const words = line.split("`");
  if (words.length % 2 === 0) return text; // inside code in a line
  const marks = words.filter((_, i) => i % 2 === 0).join(" ").split("**").length - 1;
  if (marks % 2 === 0) return text;
  if (/(?:^|[\s(])\*\*$/.test(line)) return text.slice(0, -2);
  return /(?:^|[\s(|])\*\*[^\s*]/.test(line) ? `${text.trimEnd().replace(/\*$/, "")}**` : text;
}
