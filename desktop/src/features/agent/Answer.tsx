import { Component, memo, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { ListItem, Nodes, PhrasingContent, Table } from "mdast";
import { OverlayScroll } from "../../components/OverlayScroll";
import { address, closeOpen, misleads, pieces, read, readable, typed, withAddresses, type Address, type Piece } from "./markdown";
import styles from "./Answer.module.css";

/** What the agent says, with its headings, points, code and links drawn. `live` while it is still being written. */
export const Answer = memo(function Answer({ text, live = false }: { text: string; live?: boolean }) {
  return (
    <div className={styles.answer}>
      <OrPlain text={text}>
        <Pieces text={text} live={live} />
      </OrPlain>
    </div>
  );
});

/** Should drawing an answer fail, its words are still there, and so are the turn's line and Stop. */
class OrPlain extends Component<{ text: string; children: ReactNode }, { failed: boolean }> {
  override state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  override render() {
    return this.state.failed ? <p>{readable(this.props.text)}</p> : this.props.children;
  }
}

function Pieces({ text, live }: { text: string; live: boolean }) {
  const all = useMemo(() => pieces(text), [text]);
  // Those that are finished keep their text, and aren't read or drawn again.
  return all.map((p, i) => <PieceView key={i} kind={p.kind} info={p.kind === "code" ? p.info : ""} text={live && i === all.length - 1 && p.kind === "markdown" ? closeOpen(p.text) : p.text} />);
}

const PieceView = memo(function PieceView({ kind, info, text }: { kind: Piece["kind"]; info: string; text: string }) {
  if (kind === "code") return <Code info={info} text={text} />;
  if (kind === "plain") return <p>{text}</p>;
  return draw(read(text).children, { source: text, depth: 0, inLink: false });
});

/** How deep things may stand in one another: below that, as typed. */
const DEEPEST = 10;
type In = { source: string; depth: number; inLink: boolean };

const draw = (nodes: Nodes[], at: In): ReactNode => nodes.map((n, i) => <NodeView key={i} node={n} at={at} />);

function NodeView({ node: n, at }: { node: Nodes; at: In }): ReactNode {
  if (at.depth > DEEPEST) return typed(at.source, n);
  const inside = { ...at, depth: at.depth + 1 };
  switch (n.type) {
    case "text":
      return at.inLink ? n.value : withAddresses(n.value).map((t, i) => (i % 2 ? <Web key={i} text={t} /> : t));
    case "break":
      return "\n";
    case "inlineCode":
      return <code>{n.value}</code>;
    case "strong":
      return <strong>{draw(n.children, inside)}</strong>;
    case "emphasis":
      // Stars between letters or digits multiply: 5*3*2.
      if (/\w/.test(at.source[(n.position?.start.offset ?? 0) - 1] ?? "") && /\w/.test(at.source[n.position?.end.offset ?? 0] ?? "")) return <>*{draw(n.children, inside)}*</>;
      return <em>{draw(n.children, inside)}</em>;
    case "delete":
      return <del>{draw(n.children, inside)}</del>;
    case "link":
    case "image": {
      const to = address(n.url);
      // Not somewhere a link may lead: the whole of it stays to be read.
      if (!to || at.inLink) return typed(at.source, n);
      const label = n.type === "image" ? n.alt || to.href : words(n);
      return (
        <Link to={to} label={label}>
          {n.type === "image" ? label : draw(n.children, { ...inside, inLink: true })}
        </Link>
      );
    }
    case "paragraph":
      return <p>{draw(n.children, inside)}</p>;
    case "heading":
      return <h3>{draw(n.children, inside)}</h3>;
    case "blockquote":
      return <blockquote>{draw(n.children, inside)}</blockquote>;
    case "thematicBreak":
      return <hr />;
    case "code":
      return <Code info={[n.lang, n.meta].filter(Boolean).join(" ")} text={n.value} />;
    case "list": {
      const List = n.ordered ? "ol" : "ul";
      const items = n.children.map((it) => [it, leadOf(it)] as const);
      return (
        <List data-leads={items.some(([, l]) => l) || undefined}>
          {items.map(([it, l], i) => (
            <li key={i}>
              <span className={styles.mark}>{n.ordered ? (n.start ?? 1) + i : "•"}</span>
              <div className={styles.point}>
                {l && <strong className={styles.lead}>{draw(l.lead, inside)}</strong>}
                {draw(l ? l.rest : it.children, inside)}
              </div>
            </li>
          ))}
        </List>
      );
    }
    case "table":
      return <TableView table={n} at={inside} />;
    default:
      return typed(at.source, n);
  }
}

/** The words of a node, without its signs. */
const words = (n: Nodes): string => ("value" in n ? n.value : "children" in n ? n.children.map(words).join("") : "");

/** The bold start of a point ("**Open faster**: …") stands on a line of its own; bold inside a sentence doesn't. */
function leadOf(item: ListItem): { lead: PhrasingContent[]; rest: Nodes[] } | null {
  const [first, ...others] = item.children;
  if (first?.type !== "paragraph") return null;
  const [bold, next, ...more] = first.children;
  if (bold?.type !== "strong" || next?.type !== "text") return null;
  const ends = /[:.!?]$/.test(words(bold));
  const gap = (ends ? /^\s+/ : /^(?:\s*[:.–—-]\s+|\s*\n)/).exec(next.value);
  if (!gap || (next.value.length === gap[0].length && more.length === 0)) return null;
  const last = bold.children.at(-1);
  const lead = last?.type === "text" ? [...bold.children.slice(0, -1), { ...last, value: last.value.replace(/[:.]$/, "") }] : bold.children;
  return { lead, rest: [{ ...first, children: [{ ...next, value: next.value.slice(gap[0].length) }, ...more] }, ...others] };
}

/** A word for the language needs no saying; anything more after the signs is shown, so that nothing is hidden. */
const Code = ({ info, text }: { info: string; text: string }) => (
  <pre>
    {info && !/^[\w+#.-]{1,20}$/.test(info) && <span className={styles.info}>{`${info}\n`}</span>}
    <code>{text}</code>
  </pre>
);

function TableView({ table, at }: { table: Table; at: In }) {
  const [head, ...rows] = table.children;
  const columns = Array.from({ length: Math.max(...table.children.map((r) => r.children.length)) }, (_, i) => i);
  return (
    <OverlayScroll axis="x" wrapperClassName={styles.table}>
      <table>
        <thead>
          <tr>
            {columns.map((i) => (
              <th key={i}>{draw(head?.children[i]?.children ?? [], at)}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((r, i) => (
            <tr key={i}>
              {columns.slice(0, Math.max(r.children.length, head?.children.length ?? 0)).map((j) => (
                <td key={j}>{draw(r.children[j]?.children ?? [], at)}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </OverlayScroll>
  );
}

/** An address standing in the text by itself. */
function Web({ text }: { text: string }) {
  const to = address(text);
  return to ? (
    <Link to={to} label={text}>
      {text}
    </Link>
  ) : (
    text
  );
}

/** The window can't open a browser, and following a link would replace the editor: pressing one copies its address. */
function Link({ to, label, children }: { to: Address; label: string; children: ReactNode }) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(to.href);
    } catch {
      return; // The address stays readable in the title.
    }
    setCopied(true);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setCopied(false), 1500);
  };
  return (
    <>
      {/* Not a <button>: that can't break over two lines with the sentence around it. */}
      <span
        role="button"
        tabIndex={0}
        className={styles.link}
        title={`${to.href}\nPress to copy the address`}
        onClick={() => void copy()}
        onKeyDown={(e) => {
          if (e.key !== "Enter" && e.key !== " ") return;
          e.preventDefault();
          e.stopPropagation();
          void copy();
        }}
      >
        {children}
      </span>
      {misleads(label, to.owner) && <span className={styles.owner}> ({to.owner})</span>}
      <span role="status" className={styles.copied}>
        {copied && " Address copied"}
      </span>
    </>
  );
}
