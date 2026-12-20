/**
 * A bidirectional line channel to one running engine process (`tomada-mcp`
 * speaking MCP over stdio). Each line is one complete JSON-RPC message without
 * its trailing newline. The desktop host implements this over its child
 * process; tests implement it over Node's child_process or in memory.
 *
 * Contract for implementers:
 * - `send` writes `line` plus "\n" to the process's stdin. It must not throw
 *   after exit; it may silently drop the line (the exit callback reports it).
 * - `onLine` delivers each stdout line, in order, without the newline. Empty
 *   lines may be skipped. Stderr is never delivered here.
 * - `onExit` fires once when the process ends, with its exit code (null when
 *   killed by a signal or unknown) and the last few KB of stderr, which the
 *   engine uses for diagnostics. It fires after the last `onLine`.
 * - `close` ends the process (closing stdin is enough; the engine exits when
 *   stdin closes). `onExit` still fires.
 *
 * A client registers its callbacks once, right after construction and before
 * the first `send`.
 */
export interface LineTransport {
  send(line: string): void;
  onLine(cb: (line: string) => void): void;
  onExit(cb: (code: number | null, stderrTail: string) => void): void;
  close(): void;
}
