import { useEffect, useRef } from "react";
import { FieldWhy, isTheirs, useDraft, type Began } from "../../components/useDraft";
import { written, type Count } from "../../domain/count";
import css from "./LayerProperties.module.css";

/** What a text says. Enter or leaving the field saves it, Shift and Enter starts a line; left empty, it stays as it was. */
export function WordsField({ words, disabled, onCommit }: { words: string; disabled: boolean; onCommit: (v: string, began: Began<string>) => Promise<string | null> }) {
  const draft = useDraft<string, string>(words, (text, shown) => (text.trim() && text !== shown ? { value: text } : null), onCommit);
  const text = draft.text ?? words;
  return (
    <span className={css.field}>
      <textarea
        className={css.words}
        aria-label="Words"
        aria-invalid={draft.why ? true : undefined}
        rows={text.split("\n").length}
        value={text}
        disabled={disabled}
        onChange={(e) => draft.type(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            e.currentTarget.blur();
          }
          if (e.key === "Escape" && isTheirs(e)) draft.drop();
        }}
        onBlur={draft.commit}
      />
      <FieldWhy why={draft.why} />
    </span>
  );
}

/** The words before and after a number that counts, with the one it ends at between them. */
export function AroundFields({ count, disabled, onCommit }: { count: Count; disabled: boolean; onCommit: (set: Partial<Count>, began: Began<string>) => Promise<string | null> }) {
  return (
    <span className={css.around}>
      <AroundField label="Before" words={count.before} disabled={disabled} onCommit={(before, began) => onCommit({ before }, began)} />
      <b aria-hidden>{written(count.to, count)}</b>
      <AroundField label="After" words={count.after} disabled={disabled} onCommit={(after, began) => onCommit({ after }, began)} />
    </span>
  );
}
function AroundField({ label, words, disabled, onCommit }: { label: string; words: string; disabled: boolean; onCommit: (v: string, began: Began<string>) => Promise<string | null> }) {
  const draft = useDraft<string, string>(words, (text, shown) => (text === shown ? null : { value: text }), onCommit);
  const text = draft.text ?? words;
  return (
    <span className={css.beside}>
      <textarea
        className={css.words}
        aria-label={`Words ${label.toLowerCase()} the number`}
        aria-invalid={draft.why ? true : undefined}
        placeholder={label}
        rows={text.split("\n").length}
        value={text}
        disabled={disabled}
        onChange={(e) => draft.type(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            e.currentTarget.blur();
          }
          if (e.key === "Escape" && isTheirs(e)) draft.drop();
        }}
        onBlur={draft.commit}
      />
      <FieldWhy why={draft.why} />
    </span>
  );
}

/** The colour next to it. The system's picker says nothing when it is left with the colour it began with. */
const beside = (color: string) => `#${(parseInt(color.slice(1), 16) ^ 1).toString(16).padStart(6, "0")}`;

/**
 * A colour by its swatch (the system's picker, saved when it closes) or typed as #RRGGBB. `unused`: what it shows isn't
 * drawn yet, so that choosing the same colour is a choice as well.
 */
export function ColorField({ label = "Colour", color, unused = false, disabled, onCommit }: { label?: string; color: string; unused?: boolean; disabled: boolean; onCommit: (v: string, began: Began<string>) => Promise<string | null> }) {
  const draft = useDraft<string, string>(color.toLowerCase(), (text, shown) => {
    const typed = text.trim().replace("#", "").toLowerCase();
    if (!typed) return null;
    const hex = `#${/^[0-9a-f]{3}$/.test(typed) ? [...typed].map((c) => c + c).join("") : typed}`;
    if (!/^#[0-9a-f]{6}$/.test(hex)) return { why: "Type a colour as six digits or letters from A to F, like FF8800." };
    return hex === shown && !unused ? null : { value: hex };
  }, onCommit);
  const swatch = useRef<HTMLInputElement>(null);
  const left = useRef(() => {});
  left.current = draft.commit;
  // React's onChange is the picker's every move; the browser's own "change" is the one it was left with.
  useEffect(() => {
    const el = swatch.current!;
    const done = () => left.current();
    el.addEventListener("change", done);
    return () => el.removeEventListener("change", done);
  }, []);
  useEffect(() => void (swatch.current!.value = unused ? beside(color) : color), [color, unused]);
  return (
    <>
      <span className={css.color}>
        <input ref={swatch} type="color" className={css.swatch} style={{ background: color }} aria-label={`Pick ${label === "Colour" ? "a colour" : `the ${label.toLowerCase()}`}`} defaultValue={color} disabled={disabled} onChange={(e) => draft.type(e.currentTarget.value.toUpperCase())} />
        <input
          type="text"
          aria-label={label}
          aria-invalid={draft.why ? true : undefined}
          spellCheck={false}
          value={draft.text ?? color.slice(1).toUpperCase()}
          disabled={disabled}
          onChange={(e) => draft.type(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && isTheirs(e)) e.currentTarget.blur();
            if (e.key === "Escape" && isTheirs(e)) draft.drop();
          }}
          onBlur={draft.commit}
        />
      </span>
      <FieldWhy why={draft.why} />
    </>
  );
}
