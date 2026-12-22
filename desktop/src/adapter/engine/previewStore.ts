/** The folder of prepared preview files (host.ts previewFolder), and what the store needs from the disk it is on. */
export interface PreviewFolder {
  /** Relative to the root. */
  folder: string;
  files: PreviewFile[];
  remove(name: string): Promise<void>;
  /** A file's size now. */
  bytes(name: string): Promise<number>;
  /** Free bytes on that disk; null when it can't be read. */
  free(): Promise<number | null>;
}
export interface PreviewFile {
  name: string;
  bytes: number;
  /** When it was written (ms). */
  at: number;
}

/** The folder never grows past this, nor past a tenth of the disk's free space. */
export const MOST_BYTES = 5 * 1024 ** 3;
const MOST_OF_FREE = 0.1;
/** A stretch's size until one has been drawn here: a busy two seconds at 1080p. */
const FIRST_GUESS = 4 * 1024 ** 2;

/** Prepared stretches on disk, held to a size. Each project's files start with its own prefix. */
export class PreviewStore {
  private readonly files: Map<string, PreviewFile>;

  constructor(private readonly disk: PreviewFolder) {
    this.files = new Map(disk.files.map((f) => [f.name, f]));
  }

  get folder(): string {
    return this.disk.folder;
  }

  has(name: string): boolean {
    return this.files.has(name);
  }

  async added(name: string): Promise<void> {
    this.files.set(name, { name, bytes: await this.disk.bytes(name).catch(() => FIRST_GUESS), at: Date.now() });
  }

  /** Delete the files with this prefix that aren't in `keep`: what older edits left. */
  async prune(prefix: string, keep: ReadonlySet<string>): Promise<void> {
    for (const name of this.stale(prefix, keep)) await this.remove(name);
  }

  /**
   * Make room for one more stretch: older edits of this project go first, then other projects' files, then `last` in
   * its order. Says which files went, and whether there is room now.
   */
  async room(prefix: string, keep: ReadonlySet<string>, last: readonly string[]): Promise<{ removed: string[]; fits: boolean }> {
    const free = await this.disk.free().catch(() => null);
    const most = free === null ? MOST_BYTES : Math.min(MOST_BYTES, free * MOST_OF_FREE);
    const parts = this.stretches();
    const need = parts.length ? parts.reduce((n, f) => n + f.bytes, 0) / parts.length : FIRST_GUESS;
    const fits = () => [...this.files.values()].reduce((n, f) => n + f.bytes, 0) + need <= most;
    const others = this.byAge(parts.filter((f) => !f.name.startsWith(prefix)));
    const removed: string[] = [];
    for (const name of [...this.stale(prefix, keep), ...others, ...last]) {
      if (fits()) break;
      if (await this.remove(name)) removed.push(name);
    }
    return { removed, fits: fits() };
  }

  private stretches(): PreviewFile[] {
    return [...this.files.values()].filter((f) => f.name.startsWith("part-"));
  }
  private byAge(files: PreviewFile[]): string[] {
    return files.sort((a, b) => a.at - b.at).map((f) => f.name);
  }
  private stale(prefix: string, keep: ReadonlySet<string>): string[] {
    return this.byAge(this.stretches().filter((f) => f.name.startsWith(prefix) && !keep.has(f.name)));
  }
  /** False when it can't go now (a player still has it open): it stays counted and is tried again. */
  private async remove(name: string): Promise<boolean> {
    if (!this.files.has(name)) return false;
    try {
      await this.disk.remove(name);
    } catch {
      return false;
    }
    return this.files.delete(name);
  }
}
