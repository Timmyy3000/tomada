import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent } from "react";
import { createPortal } from "react-dom";
import { Maximize, Minimize, Pause, Play, Volume2, VolumeX, X } from "lucide-react";
import { agentWorking } from "../../domain/agent";
import { formatCompact } from "../../domain/time";
import { sequenceDuration } from "../../domain/edits";
import type { SmallWindow } from "../../adapter/host/smallWindow";
import { useEditor, useEditorApi } from "../../state/store";
import { installInputModality } from "../../app/inputModality";
import { Button } from "../../components/Button";
import { CaptionOverlay } from "../captions/CaptionOverlay";
import { setMirror } from "../../live/mirror";
import { backToEditor, closePreview, usePreview, type Says } from "./store";
import { ago, editAt, useEdits, useGoToEdit, useNoteEnds, type Edit } from "./edits";
import { copyCanvas, copyLayers } from "./copy";
import { EDGES, grab, type Held } from "./grab";
import styles from "./FloatingPreview.module.css";

/** Where the viewer's own picture is copied from its elements, and nothing plays: how often it is looked at (ms). */
const LOOK_MS = 250;

/** The film in a small window over all others. It only shows it: play, pause, another place, sound. */
export function FloatingPreview() {
  const small = usePreview((s) => s.small);
  const shown = useEditor((s) => s.screen === "editor" && !!s.project);
  // It goes with the editor's film. The editor's window can be closed under it: its page goes on, unseen (src-tauri/src/preview.rs).
  const nothing = usePreview((s) => s.nothing);
  useEffect(() => {
    if (small && !shown && !nothing) closePreview();
  }, [small, shown, nothing]);
  if (!small || !(shown || nothing)) return null;
  return createPortal(shown ? <Film small={small} /> : <Nothing small={small} says={nothing!} />, small.window.document.body);
}

/** A film to watch that didn't open, with no editor's window to say so. */
function Nothing({ small, says }: { small: SmallWindow; says: Says }) {
  const page = small.window.document;
  const ready = useStyles(page);
  useEffect(() => installInputModality(page.documentElement), [page]);
  useEffect(() => void (page.title = "Tomada"), [page]);
  const onPointerDown = (e: PointerEvent) => {
    if (e.button === 0 && !(e.target as Element).closest("button")) void grab(small, "move", e).catch((err: unknown) => console.error("Floating preview: moving failed", err));
  };
  if (!ready) return null;
  return (
    <main className={styles.film} aria-label="Floating preview" onPointerDown={onPointerDown}>
      <Saying says={says} toEditor />
      <Top bare />
    </main>
  );
}

/** `toEditor`: the editor is the only way on, so its button stands here, seen without pointing. */
const Saying = ({ says, toEditor }: { says: Says; toEditor?: boolean }) => (
  <div className={styles.says} data-to-editor={toEditor || undefined}>
    <div role="status">
      <strong>{says.title}</strong>
      <span>{says.text}</span>
    </div>
    {toEditor && <Button onClick={backToEditor}>Open editor</Button>}
  </div>
);

const Top = ({ bare }: { bare?: boolean }) => (
  <div className={styles.top}>
    {bare ? (
      <span />
    ) : (
      <button type="button" className={styles.pill} onClick={backToEditor}>
        Open editor
      </button>
    )}
    <button type="button" className={styles.pill} data-square aria-label="Close the preview" title="Close the preview" onClick={closePreview}>
      <X size={15} aria-hidden />
    </button>
  </div>
);

/** The editor's styles, in the small window's page. */
function useStyles(page: Document): boolean {
  const [ready, setReady] = useState(false);
  useLayoutEffect(() => {
    const copies = [...document.querySelectorAll<HTMLLinkElement | HTMLStyleElement>('link[rel="stylesheet"], style')].map((from) => {
      const to = page.importNode(from, true);
      if (from instanceof HTMLLinkElement) (to as HTMLLinkElement).href = from.href;
      return to;
    });
    const links = copies.filter((c) => c.localName === "link").map((c) => new Promise((r) => ["load", "error"].forEach((e) => c.addEventListener(e, r, { once: true }))));
    page.head.append(...copies);
    let over = false;
    void Promise.all(links).then(() => over || setReady(true));
    return () => {
      over = true;
      copies.forEach((c) => c.remove());
    };
  }, [page]);
  return ready;
}

/** Draws the film's picture into `canvas`, whoever has it: the live preview, or the viewer's own elements. */
function usePicture(canvas: React.RefObject<HTMLCanvasElement | null>, small: SmallWindow, ready: boolean) {
  const live = usePreview((s) => s.live);
  const playing = useEditor((s) => s.playing);
  useEffect(() => {
    if (!ready || !live) return;
    return setMirror((from) => canvas.current && copyCanvas(from as HTMLCanvasElement, canvas.current));
  }, [canvas, ready, live]);
  useEffect(() => {
    if (!ready || live) return;
    const page = small.window;
    const copy = () => {
      const frame = document.querySelector<HTMLElement>("[data-film-frame]");
      if (frame && canvas.current) copyLayers(frame, canvas.current);
    };
    if (!playing) {
      copy();
      const timer = page.setInterval(copy, LOOK_MS);
      return () => page.clearInterval(timer);
    }
    let raf = page.requestAnimationFrame(function each() {
      copy();
      raf = page.requestAnimationFrame(each);
    });
    return () => page.cancelAnimationFrame(raf);
  }, [canvas, small, ready, live, playing]);
}

/** Again within this long, and it isn't started by itself once more: the person sees why in the editor (ms). */
const AGAIN_MS = 60_000;
let startedAgain = -Infinity;

/** The engine stopped: the editor's own button for it may be out of sight, so it is started again here, at the same picture. */
function useComesBack(): Says | null {
  const api = useEditorApi();
  const engine = useEditor((s) => s.engine);
  const saved = useEditor((s) => s.saveState.kind === "saved");
  const down = engine.state === "down" && !("error" in engine && engine.error !== undefined);
  const [gaveUp, giveUp] = useState(false);
  useEffect(() => {
    // Asked anew: it may be starting already.
    if (!down || api.getState().engine.state !== "down") return;
    if (Date.now() - startedAgain < AGAIN_MS || !api.getState().client.restartEngine) return giveUp(true);
    startedAgain = Date.now();
    giveUp(false);
    const { frame, restartEngine, seek } = api.getState();
    void restartEngine().then(() => api.getState().engine.state === "up" && seek(frame));
  }, [api, down]);
  if (engine.state === "up") return null;
  if (engine.state === "down" && (!down || gaveUp)) return { title: "Tomada has stopped", text: "Open the editor to start it again." };
  return { title: "Lost the film", text: `Tomada is starting again.${saved ? " Nothing you made is gone." : ""}` };
}

function Film({ small }: { small: SmallWindow }) {
  const api = useEditorApi();
  const page = small.window.document;
  const project = useEditor((s) => s.project)!;
  const frame = useEditor((s) => s.frame);
  const playing = useEditor((s) => s.playing);
  const { muted, captions, says: ofViewer } = usePreview();
  // Asked in the editor's window, which may be out of sight (AllowMedia).
  const asks = project.media.some((m) => m.asks && !m.asks.refused);
  const engineUp = useEditor((s) => s.engine.state === "up");
  const says = useComesBack() ?? (asks ? { title: "This film uses files outside its folder", text: "Open the editor to choose whether to allow them." } : ofViewer);
  const toEditor = asks && engineUp;
  const { list, note } = useEdits();
  const goToEdit = useGoToEdit();
  // Where it works is known only once its edit is in, and of an agent in another app not even that it does.
  const working = useEditor((s) => s.chats.some((c) => agentWorking(c.messages)));
  useNoteEnds();
  /** The mark pointed at. */
  const [mark, setMark] = useState<Edit | null>(null);
  const [full, setFull] = useState(false);
  const canvas = useRef<HTMLCanvasElement>(null);
  const ready = useStyles(page);
  usePicture(canvas, small, ready);
  useEffect(() => installInputModality(page.documentElement), [page]);
  useEffect(() => void (page.title = `${project.name} – Tomada`), [page, project.name]);

  const { fps } = project.sequence;
  const total = sequenceDuration(project.sequence);
  const at = total > 0 ? (Math.min(frame, total) / total) * 100 : 0;
  // What was cut from the end since has no place any more.
  const marks = list.filter((e) => e.from < total).map((e) => (e.to <= total ? e : { ...e, to: total }));
  const size = (on: boolean) => {
    setFull(on);
    small.fullScreen(on);
  };
  const onKeyDown = (e: KeyboardEvent) => {
    // The editor's own keys listen in its window: here only these act.
    if (e.key === " ") {
      e.preventDefault();
      if (!e.repeat) api.getState().togglePlay();
    } else if (e.key === "Escape" && full) size(false);
  };
  const hold = (held: Held, e: PointerEvent) => void grab(small, held, e).catch((err: unknown) => console.error("Floating preview: moving failed", err));
  const onPointerDown = (e: PointerEvent) => {
    if (e.button === 0 && !full && !(e.target as Element).closest("button, input")) hold("move", e);
  };
  if (!ready) return null;
  return (
    <>
      <main className={styles.film} aria-label={`${project.name}, floating preview`} data-full={full || undefined} onKeyDown={onKeyDown} onPointerDown={onPointerDown}>
        <canvas ref={canvas} className={styles.picture} aria-hidden />
        {captions && (
          <div className={styles.over} style={{ "--film": project.sequence.frame.width / project.sequence.frame.height } as CSSProperties}>
            <CaptionOverlay seq={project.sequence} frame={frame} />
          </div>
        )}
        {says && <Saying says={says} toEditor={toEditor} />}
        {!toEditor && <div className={styles.shade} aria-hidden />}
        <div className={styles.note} role="status">
          {note && (
            <div className={styles.new}>
              {note.back === undefined && <i aria-hidden />}
              <span>{note.back === undefined ? `New edit at ${formatCompact(note.edit.from, fps)}` : "This is the new edit"}</span>
              <button type="button" onClick={goToEdit}>
                {note.back === undefined ? "View" : `Back to ${formatCompact(note.back, fps)}`}
              </button>
            </div>
          )}
          {!note && working && (
            <div className={styles.new} data-working>
              <i aria-hidden />
              <span>The agent is working</span>
            </div>
          )}
        </div>
        <Top bare={toEditor} />
        <div className={styles.track}>
          <span className={styles.rail} />
          <span className={styles.played} style={{ width: `${at}%` }} />
          {marks.map((e) => (
            <span key={e.n} className={styles.mark} data-new={e.n === mark?.n || e.n === note?.edit.n || undefined} style={{ left: `${(e.from / total) * 100}%`, width: `${((e.to - e.from) / total) * 100}%` }} />
          ))}
          <span className={styles.knob} style={{ left: `${at}%` }} />
          <input
            type="range"
            aria-label="Playhead"
            min={0}
            max={total}
            value={Math.min(frame, total)}
            disabled={total <= 0}
            aria-valuetext={`${formatCompact(frame, fps)} of ${formatCompact(total, fps)}`}
            onChange={(e) => api.getState().seek(Number(e.currentTarget.value))}
            onPointerMove={(e) => {
              const { left, width } = e.currentTarget.getBoundingClientRect();
              // Its ends are half a knob outside the line.
              const px = (width - 12) / total;
              setMark(editAt(marks, (e.clientX - left - 6) / px, 3 / px) ?? null);
            }}
            onPointerLeave={() => setMark(null)}
          />
          {mark && marks.some((e) => e.n === mark.n) && (
            <div className={styles.tip} style={{ left: `clamp(98px, ${(((mark.from + mark.to) / 2 / total) * 100).toFixed(2)}%, 100% - 98px)` }}>
              <strong>{mark.says}</strong>
              <span>
                {formatCompact(mark.from, fps)}, {ago(Date.now() - mark.at)}
              </span>
            </div>
          )}
        </div>
        <div className={styles.controls}>
          <button type="button" className={styles.icon} data-play aria-label={playing ? "Pause" : "Play"} disabled={total <= 0} onClick={() => api.getState().togglePlay()}>
            {playing ? <Pause size={19} aria-hidden /> : <Play size={19} aria-hidden />}
          </button>
          <span className={styles.time}>{formatCompact(frame, fps)}</span>
          <span className={styles.total}>/ {formatCompact(total, fps)}</span>
          <span className={styles.space} />
          <button type="button" className={styles.icon} aria-label="Mute preview" aria-pressed={muted} onClick={() => usePreview.setState({ muted: !muted })}>
            {muted ? <VolumeX size={17} aria-hidden /> : <Volume2 size={17} aria-hidden />}
          </button>
          <button type="button" className={styles.icon} aria-label={full ? "Leave full screen" : "Full screen"} onClick={() => size(!full)}>
            {full ? <Minimize size={16} aria-hidden /> : <Maximize size={16} aria-hidden />}
          </button>
        </div>
      </main>
      {/* Beside the film, not in it: its round corners would cut theirs off. */}
      {!full &&
        EDGES.map((edge) => (
          <span
            key={edge}
            className={styles.edge}
            data-edge={edge}
            aria-hidden
            onPointerDown={(e) => {
              e.stopPropagation();
              if (e.button === 0) hold(edge, e);
            }}
          />
        ))}
    </>
  );
}
