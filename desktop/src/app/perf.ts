/**
 * A tiny always-on performance trace. Hot paths call `span(name)` and close
 * it when the step ends; each closed span costs one `performance.now()` and
 * one slot write in a fixed ring buffer, so it can stay on in release builds.
 *
 * The operator reads it without devtools ("Copy performance report" in
 * Settings, or Ctrl+Alt+Shift+P anywhere) and scripts read it through
 * `window.__tomadaPerf`.
 */

export interface PerfEntry {
  /** Dotted step name, e.g. "import.copy". */
  name: string;
  /** Milliseconds since the page started (performance.timeOrigin). */
  start: number;
  /** Milliseconds; 0 for a point mark. */
  duration: number;
  /** Free text that tells runs apart: a file name, a kind, a count. */
  detail?: string;
}

const CAPACITY = 1024;
const ring: (PerfEntry | undefined)[] = new Array(CAPACITY);
let next = 0;
let total = 0;

const clock: () => number = typeof performance !== "undefined" ? () => performance.now() : () => Date.now();

export const now = clock;

/** Record a finished step. `start` is a value from `now()`. */
export function record(name: string, start: number, end: number = clock(), detail?: string): number {
  const duration = end - start;
  ring[next] = detail === undefined ? { name, start, duration } : { name, start, duration, detail };
  next = (next + 1) % CAPACITY;
  total++;
  return duration;
}

/** A point in time, such as "home.usable". */
export function mark(name: string, detail?: string): void {
  const t = clock();
  record(name, t, t, detail);
}

/** Start a step now; call the returned function when it ends. Returns the duration. */
export function span(name: string, detail?: string): (endDetail?: string) => number {
  const start = clock();
  return (endDetail) => record(name, start, clock(), endDetail ?? detail);
}

/** Run `fn` once the next frame has been painted (or soon, where there are no frames). */
export function afterPaint(fn: () => void): void {
  if (typeof requestAnimationFrame === "function" && typeof document !== "undefined" && document.visibilityState !== "hidden") {
    requestAnimationFrame(() => setTimeout(fn, 0));
  } else {
    setTimeout(fn, 0);
  }
}

/** Time a promise. Failed runs are recorded with "failed" in their detail. */
export async function measure<T>(name: string, fn: () => Promise<T>, detail?: string): Promise<T> {
  const start = clock();
  try {
    const v = await fn();
    record(name, start, clock(), detail);
    return v;
  } catch (e) {
    record(name, start, clock(), detail === undefined ? "failed" : `${detail} (failed)`);
    throw e;
  }
}

/** Entries oldest first. At most the last CAPACITY are kept. */
export function entries(): PerfEntry[] {
  const out: PerfEntry[] = [];
  const n = Math.min(total, CAPACITY);
  for (let i = 0; i < n; i++) {
    const e = ring[(next - n + i + CAPACITY) % CAPACITY];
    if (e) out.push(e);
  }
  return out;
}

export function clear(): void {
  ring.fill(undefined);
  next = 0;
  total = 0;
}

const ms = (v: number) => (v >= 100 ? v.toFixed(0) : v.toFixed(1));

function quantile(sorted: number[], q: number): number {
  if (sorted.length === 0) return 0;
  const i = Math.min(sorted.length - 1, Math.max(0, Math.ceil(q * sorted.length) - 1));
  return sorted[i]!;
}

function table(head: string[], rows: string[][], right: Set<number>): string {
  const widths = head.map((h, i) => Math.max(h.length, ...rows.map((r) => (r[i] ?? "").length)));
  const line = (cells: string[]) =>
    cells
      .map((c, i) => (right.has(i) ? c.padStart(widths[i]!) : c.padEnd(widths[i]!)))
      .join("  ")
      .trimEnd();
  return [line(head), line(widths.map((w) => "-".repeat(w))), ...rows.map(line)].join("\n");
}

/**
 * A plain-text report: a summary per step (count, median, p95, max, total),
 * then the most recent entries in order. Paste-friendly, fixed-width.
 */
export function report(options: { recent?: number; title?: string } = {}): string {
  const all = entries();
  const by = new Map<string, number[]>();
  for (const e of all) {
    let list = by.get(e.name);
    if (!list) by.set(e.name, (list = []));
    list.push(e.duration);
  }
  const summary = [...by.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([name, d]) => {
      const sorted = [...d].sort((x, y) => x - y);
      const sum = d.reduce((a, b) => a + b, 0);
      return [name, String(d.length), ms(quantile(sorted, 0.5)), ms(quantile(sorted, 0.95)), ms(sorted[sorted.length - 1] ?? 0), ms(sum)];
    });
  const recent = all.slice(-(options.recent ?? 80)).map((e) => [ms(e.start), ms(e.duration), e.name, e.detail ?? ""]);
  const env = typeof navigator !== "undefined" ? navigator.userAgent : "unknown";
  return [
    options.title ?? "Tomada performance report",
    `Taken ${new Date().toISOString()}, ${total} entries recorded (last ${all.length} kept). Times in ms.`,
    `Agent: ${env}`,
    "",
    "Summary per step",
    table(["step", "n", "median", "p95", "max", "total"], summary, new Set([1, 2, 3, 4, 5])),
    "",
    `Most recent ${recent.length} entries (start = ms since launch)`,
    table(["start", "ms", "step", "detail"], recent, new Set([0, 1])),
    "",
  ].join("\n");
}

/** Copy the report to the clipboard. Resolves false when nothing could be copied. */
export async function copyReport(): Promise<boolean> {
  const text = report();
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Older WebViews: a hidden textarea and execCommand.
    try {
      const area = document.createElement("textarea");
      area.value = text;
      area.setAttribute("readonly", "");
      area.style.position = "fixed";
      area.style.opacity = "0";
      document.body.appendChild(area);
      area.select();
      const ok = document.execCommand("copy");
      area.remove();
      return ok;
    } catch {
      return false;
    }
  }
}

/** Ctrl+Alt+Shift+P, the report shortcut. */
export const isReportShortcut = (e: KeyboardEvent) => (e.ctrlKey || e.metaKey) && e.altKey && e.shiftKey && e.code === "KeyP";

export interface PerfApi {
  entries: typeof entries;
  report: typeof report;
  clear: typeof clear;
  copyReport: typeof copyReport;
  mark: typeof mark;
}

declare global {
  interface Window {
    __tomadaPerf?: PerfApi;
  }
}

if (typeof window !== "undefined") window.__tomadaPerf = { entries, report, clear, copyReport, mark };
