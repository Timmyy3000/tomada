/** Parts of a model's id that are written in capitals. */
const CAPITALS = /^(gpt|oss|glm|\d+(\.\d+)?[bkm])$/i;

/** An id, or a name written like one, in words: "gpt-6.3-astra" → "GPT 6.3 Astra", "claude-opus-5-6[1m]" → "Claude Opus 5.6 (1M)". */
function inWords(name: string): string {
  // Already words, but for a hyphen or two.
  if (/\s/.test(name)) return name.replace(/(\w)[-_](?=\w)/g, "$1 ");
  const long = /\[1m\]$/i.test(name);
  const bare = name
    .replace(/\[1m\]$/i, "")
    // Where it is served from, which build of it, and its date: the exact id says those.
    .replace(/^.*(?=claude-)/i, "")
    .replace(/^.*\/(?=.)/, "")
    .replace(/-v\d+:\d+$/, "")
    .replace(/[-@](\d{8}|\d{4}-\d{2}-\d{2}|latest)$/, "");
  const parts: string[] = [];
  for (const part of bare.split(/[-_:]+/).filter(Boolean)) {
    const last = parts.at(-1);
    // "5-6" is version 5.6.
    if (last && /^\d{1,2}$/.test(last) && /^\d{1,2}$/.test(part)) parts[parts.length - 1] = `${last}.${part}`;
    else parts.push(CAPITALS.test(part) ? part.toUpperCase() : /^o\d/.test(part) ? part : part.charAt(0).toUpperCase() + part.slice(1));
  }
  return (parts.join(" ") || name) + (long ? " (1M)" : "");
}

/**
 * A model as Tomada names it to people: normal words, no hyphens, no ids. `exact` is the model behind a name that
 * doesn't say all of it: "Opus" for "claude-opus-5-6" is "Claude Opus 5.6", and "Opus (1M)" keeps its "(1M)".
 * Only for reading: what a provider is sent is always its own id.
 */
export function modelName(name: string, exact?: string | null): string {
  const said = inWords(name);
  const full = exact ? inWords(exact) : "";
  const family = /^Claude (?:[\d.]+ )?([A-Z][a-z]*)/.exec(full)?.[1];
  if (!family) return said;
  const long = full.endsWith(" (1M)") && !/1M/i.test(said);
  const plain = full.replace(/ \(1M\)$/, "");
  const named = said.replace(new RegExp(`(\\bClaude )?([\\d.]+ )?\\b${family}\\b( \\d[\\d.]*)?`, "i"), plain);
  return long && named !== said ? `${named} (1M)` : named;
}

/**
 * The model's own name, without its maker's: "Opus 5.6", "6.3 Astra". Only where its mark is
 * beside it; a sentence says the whole name. A provider's own default is just "Default".
 */
export const shortModelName = (name: string): string => (/^(Claude Code|Codex) default$/.test(name) ? "Default" : name.replace(/^(Claude|GPT) (?=\S)/, ""));
