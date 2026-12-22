/** The part of Markdown that agents write, read into plain data: never HTML. What isn't recognised stays as typed. */
export type Block =
  | { kind: "text" | "heading" | "code"; text: string }
  | { kind: "quote"; blocks: Block[] }
  | { kind: "list"; ordered: boolean; items: Item[] }
  | { kind: "table"; head: string[]; rows: string[][] }
  | { kind: "rule" };
/** `lead` is the bold start of a point ("**Open faster**: …"), which stands on a line of its own. */
export type Item = { mark: string; lead: string | null; blocks: Block[] };
export type Span = { kind: "text"; text: string } | { kind: "code"; text: string } | { kind: "strong"; spans: Span[] } | { kind: "em"; spans: Span[] } | { kind: "del"; spans: Span[] } | { kind: "link"; href: string; spans: Span[] };

const FENCE = /^\s*(`{3,}|~{3,})/;
const HEADING = /^ {0,3}#{1,6}\s+(.*?)\s*#*$/;
const RULE = /^ {0,3}(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,})$/;
const QUOTE = /^ {0,3}> ?/;
const ITEM = /^(\s*)([-*+•]|\d{1,4}[.)])\s+(?=\S)/;
const TABLE_LINE = /^\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|?\s*$/;
const LEAD = /^\*\*(?=\S)([^*]+)\*\*(\s*[:.–—-]\s+|\s*\n|(?<=[:.!?]\*\*)\s+)(?=\S)/;

const indent = (line: string) => line.length - line.trimStart().length;
const cells = (line: string) =>
  line
    .trim()
    .replace(/^\||\|$/g, "")
    .split(/(?<!\\)\|/)
    .map((c) => c.trim().replace(/\\\|/g, "|"));

export function parseBlocks(text: string): Block[] {
  return blocksOf(text.replace(/\r\n?/g, "\n").replace(/\t/g, "    ").split("\n"));
}

function blocksOf(lines: string[]): Block[] {
  const out: Block[] = [];
  const table = (i: number) => lines[i]!.includes("|") && lines[i + 1]?.includes("|") && TABLE_LINE.test(lines[i + 1]!);
  const starts = (i: number) => FENCE.test(lines[i]!) || HEADING.test(lines[i]!) || RULE.test(lines[i]!) || QUOTE.test(lines[i]!) || ITEM.test(lines[i]!) || table(i);
  let i = 0;
  while (i < lines.length) {
    const line = lines[i]!;
    if (!line.trim()) {
      i++;
      continue;
    }
    const fence = FENCE.exec(line)?.[1];
    if (fence) {
      const code: string[] = [];
      const by = indent(line);
      // A block still being written has no end yet.
      for (i++; i < lines.length && !(lines[i]!.trim().startsWith(fence) && /^[`~]+$/.test(lines[i]!.trim())); i++) code.push(lines[i]!.slice(Math.min(by, indent(lines[i]!))));
      i++;
      out.push({ kind: "code", text: code.join("\n") });
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading) {
      out.push({ kind: "heading", text: heading[1]! });
      i++;
      continue;
    }
    if (RULE.test(line)) {
      out.push({ kind: "rule" });
      i++;
      continue;
    }
    if (QUOTE.test(line)) {
      const inner: string[] = [];
      for (; i < lines.length && QUOTE.test(lines[i]!); i++) inner.push(lines[i]!.replace(QUOTE, ""));
      out.push({ kind: "quote", blocks: blocksOf(inner) });
      continue;
    }
    if (table(i)) {
      const head = cells(line);
      const rows: string[][] = [];
      for (i += 2; i < lines.length && lines[i]!.trim() && lines[i]!.includes("|"); i++) rows.push(cells(lines[i]!));
      out.push({ kind: "table", head, rows });
      continue;
    }
    const first = ITEM.exec(line);
    if (first) {
      const ordered = /\d/.test(first[2]!);
      const at = first[1]!.length;
      const items: Item[] = [];
      while (i < lines.length) {
        const m = ITEM.exec(lines[i]!);
        if (!m || m[1]!.length > at + 1 || /\d/.test(m[2]!) !== ordered || RULE.test(lines[i]!)) break;
        const body = [lines[i]!.slice(m[0].length)];
        const own = m[1]!.length;
        for (i++; i < lines.length; i++) {
          const next = lines[i]!;
          if (!next.trim()) {
            // An empty line stays inside the point only when what follows is indented under it.
            const after = lines.slice(i + 1).find((l) => l.trim());
            if (after === undefined || indent(after) <= own) break;
            body.push("");
          } else if (indent(next) > own) body.push(next.slice(Math.min(indent(next), m[0].length)));
          else if (starts(i)) break;
          else body.push(next);
        }
        const joined = body.join("\n");
        const lead = LEAD.exec(joined);
        items.push({ mark: ordered ? m[2]!.slice(0, -1) : "•", lead: lead ? lead[1]!.replace(/[:.]$/, "") : null, blocks: blocksOf((lead ? joined.slice(lead[0].length) : joined).split("\n")) });
        // Points with an empty line between them are still one list.
        let j = i;
        while (j < lines.length && !lines[j]!.trim()) j++;
        if (j < lines.length && ITEM.test(lines[j]!)) i = j;
      }
      out.push({ kind: "list", ordered, items });
      continue;
    }
    const words = [line.trim()];
    for (i++; i < lines.length && lines[i]!.trim() && !starts(i); i++) words.push(lines[i]!.trim());
    out.push({ kind: "text", text: words.join("\n") });
  }
  return out;
}

const INLINE = new RegExp(
  [
    String.raw`\\([\\\x60*_{}\[\]()#+.!|~>-])`, // 1: an escaped sign
    String.raw`(\x60+)([^\n]*?[^\x60\n])\2(?!\x60)`, // 2, 3: code
    String.raw`\*\*(?=\S)([^\n]*?\S)\*\*(?!\*)`, // 4: bold
    String.raw`(?<!\w)__(?=\S)([^\n]*?\S)__(?!\w)`, // 5: bold
    String.raw`(?<![\w*])\*(?=[^\s*])([^*\n]*[^\s*])\*(?![\w*])`, // 6: italic
    String.raw`(?<!\w)_(?=[^\s_])([^_\n]*[^\s_])_(?!\w)`, // 7: italic
    String.raw`~~(?=\S)([^\n]*?\S)~~`, // 8: struck out
    String.raw`!?\[([^\]\n]+)\]\(<?([^)\n]*?)>?(?:\s+"[^"\n]*")?\)`, // 9, 10: a link, or a picture as a link
    String.raw`(https?:\/\/[^\s<>]*[^\s<>.,;:!?'")\]*_])`, // 11: an address on its own
    String.raw`(<br\s*\/?>)`, // 12: a line break, in tables
  ].join("|"),
  "g",
);

export function parseSpans(text: string): Span[] {
  const out: Span[] = [];
  const say = (t: string) => {
    const last = out.at(-1);
    if (last?.kind === "text") last.text += t;
    else if (t) out.push({ kind: "text", text: t });
  };
  let at = 0;
  for (const m of text.matchAll(INLINE)) {
    say(text.slice(at, m.index));
    at = m.index + m[0].length;
    if (m[1] !== undefined) say(m[1]);
    else if (m[3] !== undefined) out.push({ kind: "code", text: m[3].trim() });
    else if (m[4] ?? m[5]) out.push({ kind: "strong", spans: parseSpans((m[4] ?? m[5])!) });
    else if (m[6] ?? m[7]) out.push({ kind: "em", spans: parseSpans((m[6] ?? m[7])!) });
    else if (m[8]) out.push({ kind: "del", spans: parseSpans(m[8]) });
    else if (m[9]) out.push({ kind: "link", href: m[10] ?? "", spans: parseSpans(m[9]) });
    else if (m[11]) out.push({ kind: "link", href: m[11], spans: [{ kind: "text", text: m[11] }] });
    else say("\n");
  }
  say(text.slice(at));
  return out;
}

/** While an answer is being written, a bold start that has no end yet shows as bold, not as its signs. */
export function closeOpen(text: string): string {
  const line = text.slice(text.lastIndexOf("\n") + 1);
  if (/\*\*$/.test(line)) return (line.match(/\*\*/g)!.length % 2 === 1 ? text.slice(0, -2) : text);
  return (line.match(/\*\*/g)?.length ?? 0) % 2 === 1 ? `${text.trimEnd()}**` : text;
}
