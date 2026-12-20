/**
 * Turns a stream of byte chunks into complete lines. A chunk may end mid-line
 * or even mid-character, so bytes are decoded as a stream and the unfinished
 * tail is kept until its newline arrives. Accepts "\n" and "\r\n".
 */
export class LineSplitter {
  private readonly decoder = new TextDecoder("utf-8");
  private pending = "";

  /** Feed a chunk; returns the lines it completed, without line endings. */
  push(chunk: Uint8Array | string): string[] {
    this.pending += typeof chunk === "string" ? chunk : this.decoder.decode(chunk, { stream: true });
    const parts = this.pending.split("\n");
    this.pending = parts.pop() ?? "";
    return parts.map(stripCr);
  }

  /** End of stream: returns the unterminated last line, if any. */
  flush(): string[] {
    const rest = this.pending + this.decoder.decode();
    this.pending = "";
    return rest === "" ? [] : [stripCr(rest)];
  }
}

function stripCr(line: string): string {
  return line.endsWith("\r") ? line.slice(0, -1) : line;
}

/** Keeps the last `maxChars` characters of a text stream, cut at a line start when possible. */
export class TailBuffer {
  private text = "";
  private readonly decoder = new TextDecoder("utf-8");

  constructor(private readonly maxChars = 8192) {}

  push(chunk: Uint8Array | string): void {
    this.text += typeof chunk === "string" ? chunk : this.decoder.decode(chunk, { stream: true });
    if (this.text.length > this.maxChars) {
      const cut = this.text.slice(-this.maxChars);
      const nl = cut.indexOf("\n");
      this.text = nl >= 0 && nl < cut.length - 1 ? cut.slice(nl + 1) : cut;
    }
  }

  toString(): string {
    return this.text;
  }
}
