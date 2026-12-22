import { memo, useEffect, useRef, useState, type ReactNode } from "react";
import { OverlayScroll } from "../../components/OverlayScroll";
import { closeOpen, parseBlocks, parseSpans, type Block, type Span } from "./markdown";
import styles from "./Answer.module.css";

/** What the agent says, with its headings, points, code and links drawn. `live` while it is still being written. */
export const Answer = memo(function Answer({ text, live = false }: { text: string; live?: boolean }) {
  return <div className={styles.answer}>{blocks(parseBlocks(live ? closeOpen(text) : text))}</div>;
});

const blocks = (list: Block[]): ReactNode => list.map((b, i) => <BlockView key={i} block={b} />);
const spans = (text: string) => parseSpans(text).map((s, i) => <SpanView key={i} span={s} />);

function BlockView({ block: b }: { block: Block }) {
  switch (b.kind) {
    case "text":
      return <p>{spans(b.text)}</p>;
    case "heading":
      return <h3>{spans(b.text)}</h3>;
    case "code":
      return (
        <pre>
          <code>{b.text}</code>
        </pre>
      );
    case "quote":
      return <blockquote>{blocks(b.blocks)}</blockquote>;
    case "rule":
      return <hr />;
    case "list": {
      const List = b.ordered ? "ol" : "ul";
      return (
        <List data-leads={b.items.some((it) => it.lead !== null) || undefined}>
          {b.items.map((it, i) => (
            <li key={i}>
              <span className={styles.mark}>{it.mark}</span>
              <div className={styles.point}>
                {it.lead !== null && <strong className={styles.lead}>{spans(it.lead)}</strong>}
                {blocks(it.blocks)}
              </div>
            </li>
          ))}
        </List>
      );
    }
    case "table":
      return (
        <OverlayScroll axis="x" wrapperClassName={styles.table}>
          <table>
            <thead>
              <tr>
                {b.head.map((c, i) => (
                  <th key={i}>{spans(c)}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {b.rows.map((r, i) => (
                <tr key={i}>
                  {b.head.map((_, j) => (
                    <td key={j}>{spans(r[j] ?? "")}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </OverlayScroll>
      );
  }
}

function SpanView({ span: s }: { span: Span }): ReactNode {
  if (s.kind === "text") return s.text;
  if (s.kind === "code") return <code>{s.text}</code>;
  const inner = s.spans.map((x, i) => <SpanView key={i} span={x} />);
  if (s.kind === "strong") return <strong>{inner}</strong>;
  if (s.kind === "em") return <em>{inner}</em>;
  return s.kind === "del" ? <del>{inner}</del> : <Link href={s.href}>{inner}</Link>;
}

/** The window can't open a browser, and following a link would replace the editor: pressing one copies its address. */
function Link({ href, children }: { href: string; children: ReactNode }) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(href);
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
        title={`${href}\nPress to copy the address`}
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
      <span role="status" className={styles.copied}>
        {copied && " Address copied"}
      </span>
    </>
  );
}
