import { useEffect, useLayoutEffect, useMemo, useRef } from "react";
import { CircleAlert, Loader } from "lucide-react";
import { Button } from "../../components/Button";
import type { ImportStage, ImportTile } from "../../adapter/importQueue";
import { record, now } from "../../app/perf";
import { useEditor, useEditorApi } from "../../state/store";
import styles from "./ImportTiles.module.css";

const STAGE_TEXT: Record<Exclude<ImportStage, "failed" | "ready">, string> = {
  queued: "Waiting…",
  copying: "Copying into the project…",
  reading: "Reading…",
};

const EMPTY: ImportTile[] = [];

/**
 * One tile per file being imported into the open project, shown the moment
 * the files are dropped or picked. A finished file's tile is replaced by its
 * row in the list; a failed one stays with the reason and a Retry.
 */
export function ImportTiles() {
  const api = useEditorApi();
  const projectId = useEditor((s) => s.project?.id ?? null);
  const all = useEditor((s) => s.importTiles ?? EMPTY);
  const tiles = useMemo(() => all.filter((t) => t.projectId === projectId), [all, projectId]);

  // Perf: time from queueing to the tile being on screen, once per tile.
  const seen = useRef(new Set<string>());
  useLayoutEffect(() => {
    for (const t of tiles) {
      if (seen.current.has(t.key)) continue;
      seen.current.add(t.key);
      record("import.tileShown", t.queuedAt, now(), t.name);
    }
  }, [tiles]);
  useEffect(() => {
    // Forget keys that are gone, so the set stays small.
    const live = new Set(all.map((t) => t.key));
    for (const k of seen.current) if (!live.has(k)) seen.current.delete(k);
  }, [all]);

  if (tiles.length === 0) return null;
  const busy = tiles.filter((t) => t.stage !== "failed").length;
  return (
    <section className={styles.tiles} aria-label="Imports">
      <p className="visually-hidden" role="status" aria-live="polite">
        {busy > 0 ? `Importing ${busy} ${busy === 1 ? "file" : "files"}.` : ""}
      </p>
      <ul className={styles.list}>
        {tiles.map((t) => (
          <li key={t.key} className={styles.tile} data-stage={t.stage} data-import-key={t.key} title={t.name}>
            <span className={styles.thumb} aria-hidden>
              {t.stage === "failed" ? <CircleAlert size={16} /> : <Loader size={16} className={styles.spin} />}
            </span>
            <span className={styles.text}>
              <span className={styles.name}>{t.name}</span>
              {t.stage === "failed" ? (
                <span className={styles.error}>Couldn't import it. {t.reason}</span>
              ) : (
                <span className={styles.meta}>{STAGE_TEXT[t.stage as keyof typeof STAGE_TEXT] ?? "Reading…"}</span>
              )}
            </span>
            {t.stage === "failed" && (
              <span className={styles.actions}>
                {t.retryable && (
                  <Button compact onClick={() => api.getState().retryImport(t.key)} aria-label={`Retry ${t.name}`}>
                    Retry
                  </Button>
                )}
                <Button compact variant="quiet" onClick={() => api.getState().dismissImport(t.key)} aria-label={`Dismiss ${t.name}`}>
                  Dismiss
                </Button>
              </span>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}
