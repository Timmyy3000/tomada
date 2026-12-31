import { filmOf } from "../domain/versions";
import { useCallback, useEffect, useMemo, useReducer, useRef, type ReactNode } from "react";
import type { Frames, Project } from "../domain/types";
import { cancelFrame, filmSeen, nextFrame } from "../app/clock";
import { usePreview } from "../features/preview/store";
import { sequenceDuration } from "../domain/edits";
import { useEditor, useEditorApi } from "../state/store";
import { LiveEngine } from "./engine";
import { onMirror } from "./mirror";
import { setUsedQuality, usePreviewQuality } from "./quality";
import { useLivePreviewOn } from "./setting";
import styles from "./live.module.css";

/** A viewer being resized asks for its new size once it stands still (ms). */
const RESIZE_MS = 150;

export interface LivePicture {
  /** The live picture is the one on screen: the viewer draws none of its own. */
  covers: boolean;
  /** It is the very frame at the playhead. */
  here: boolean;
  /** Try again what the engine could not draw. */
  retry: () => void;
  /** It was the one on screen, and stays behind the viewer's own until that is there. */
  under: boolean;
  /** The canvas, for the picture's frame, told whether the viewer's own picture is on screen. Null where there is no live preview. */
  canvas: (arrived: boolean) => ReactNode;
}

/**
 * The film as the engine draws it while it plays (live/engine.ts), in place of the viewer's own picture.
 * `on`: false while the viewer shows something the engine doesn't have (a source file, a change being tried).
 */
export function useLivePicture(project: Project, frame: Frames, playing: boolean, on: boolean): LivePicture {
  const api = useEditorApi();
  const client = useEditor((s) => s.client);
  const wantsLive = useLivePreviewOn();
  const start = !!client.liveEngine && wantsLive;
  // Into a scene and back is the same film, with the same engine: it opens the other one.
  const filmId = filmOf(project.id);
  const quality = usePreviewQuality();
  const canvas = useRef<HTMLCanvasElement>(null);
  const live = useRef<LiveEngine | null>(null);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const [size, measured] = useReducer((was: { width: number; height: number }, now: { width: number; height: number }) => (was.width === now.width && was.height === now.height ? was : now), { width: 0, height: 0 });

  useEffect(() => {
    const el = canvas.current;
    if (!start || !el) return;
    let said = "";
    const engine = new LiveEngine(el, () => client.liveEngine!(filmId), () => {
      setUsedQuality(engine.draws);
      // While playing, the playhead renders each frame already: only what changes for the viewer.
      const now = `${engine.covers} ${engine.blank} ${api.getState().playing ? "" : `${engine.shown?.frame} ${engine.shown?.revision}`}`;
      if (now !== said) redraw();
      said = now;
    });
    live.current = engine;
    // Only while there is something to draw: a paused film costs nothing.
    let raf = 0;
    const tick = () => {
      raf = 0;
      engine.tick(api.getState().frame);
      if (engine.busy) engine.wake();
    };
    engine.wake = () => void (raf ||= nextFrame(tick));
    const stop = onMirror(() => engine.again());
    return () => {
      stop();
      cancelFrame(raf);
      engine.close();
      live.current = null;
    };
  }, [api, client, start, filmId]);

  // After the engine is there, and before it is shown a place.
  useEffect(() => live.current?.prefer(quality), [quality, start, filmId, client, api]);

  useEffect(() => {
    const el = canvas.current?.parentElement;
    if (!start || !el || typeof ResizeObserver === "undefined") return;
    const measure = () => measured({ width: Math.round(el.clientWidth * devicePixelRatio), height: Math.round(el.clientHeight * devicePixelRatio) });
    measure();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const watch = new ResizeObserver(() => {
      clearTimeout(timer);
      timer = setTimeout(measure, RESIZE_MS);
    });
    watch.observe(el);
    return () => {
      clearTimeout(timer);
      watch.disconnect();
    };
  }, [start]);

  const [seen, look] = useReducer(filmSeen, undefined, filmSeen);
  useEffect(() => {
    document.addEventListener("visibilitychange", look);
    const stop = usePreview.subscribe(look);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", look);
    };
  }, []);

  const seq = project.sequence;
  const total = sequenceDuration(seq);
  // Every edit, the app's or an agent's, gives a new project object.
  const film = useMemo(() => client.livePicture?.(project.id) ?? null, [client, project]);
  const active = start && on && !!film && total > 0 && size.width > 0 && (seen || playing);
  const at = Math.min(frame, total - 1);
  useEffect(() => {
    live.current?.show(active ? { ...film!, frame: at, playing: playing && frame < total, fps: seq.fps, film: seq.frame, view: size } : null);
  }, [active, film, at, playing, frame < total, seq.fps, seq.frame.width, seq.frame.height, size, start, project.id]);

  const retry = useCallback(() => live.current?.retry(), []);
  const covers = active && !!live.current?.covers;
  const shown = live.current?.shown;
  /** The project whose live picture is still on the canvas, until the viewer's own has taken over. */
  const behind = useRef<string | null>(null);
  if (covers) behind.current = project.id;
  else if (!start || behind.current !== project.id || live.current?.blank) behind.current = null;
  return {
    covers,
    retry,
    here: covers && shown?.frame === at && shown.revision === film.revision,
    under: !covers && behind.current !== null,
    canvas: (arrived) => {
      if (arrived && !covers) behind.current = null;
      return start ? <canvas ref={canvas} className={styles.live} data-live={covers ? "covers" : behind.current ? "under" : "off"} data-way={live.current?.way ?? undefined} aria-hidden /> : null;
    },
  };
}
