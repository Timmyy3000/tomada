import { useCallback, useEffect, useMemo, useReducer, useRef, type ReactNode } from "react";
import type { Frames, Project } from "../domain/types";
import { sequenceDuration } from "../domain/edits";
import { useEditor, useEditorApi } from "../state/store";
import { LiveEngine } from "./engine";
import styles from "./live.module.css";

/** How long the last live picture stays under what the viewer draws itself, while that loads (ms). */
const STAYS_MS = 1000;
/** A viewer being resized asks for its new size once it stands still (ms). */
const RESIZE_MS = 150;

export interface LivePicture {
  /** The live picture is the one on screen: the viewer draws none of its own. */
  covers: boolean;
  /** It is the very frame at the playhead. */
  here: boolean;
  /** Try again what the engine could not draw. */
  retry: () => void;
  /** The canvas, for the picture's frame. Null where there is no live preview. */
  canvas: ReactNode;
}

/**
 * The film as the engine draws it while it plays (live/engine.ts), in place of the viewer's own picture.
 * `on`: false while the viewer shows something the engine doesn't have (a source file, a change being tried).
 */
export function useLivePicture(project: Project, frame: Frames, playing: boolean, on: boolean): LivePicture {
  const api = useEditorApi();
  const client = useEditor((s) => s.client);
  const start = !!client.liveEngine;
  const canvas = useRef<HTMLCanvasElement>(null);
  const live = useRef<LiveEngine | null>(null);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const [size, measured] = useReducer((was: { width: number; height: number }, now: { width: number; height: number }) => (was.width === now.width && was.height === now.height ? was : now), { width: 0, height: 0 });

  useEffect(() => {
    const el = canvas.current;
    if (!start || !el) return;
    let said = "";
    const engine = new LiveEngine(el, () => client.liveEngine!(project.id), () => {
      // While playing, the playhead renders each frame already: only what changes for the viewer.
      const now = `${engine.covers} ${api.getState().playing ? "" : `${engine.shown?.frame} ${engine.shown?.revision}`}`;
      if (now !== said) redraw();
      said = now;
    });
    live.current = engine;
    let raf = requestAnimationFrame(function tick() {
      raf = requestAnimationFrame(tick);
      engine.tick(api.getState().frame);
    });
    return () => {
      cancelAnimationFrame(raf);
      engine.close();
      live.current = null;
    };
  }, [api, client, start, project.id]);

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

  const [seen, look] = useReducer(() => document.visibilityState !== "hidden", undefined, () => document.visibilityState !== "hidden");
  useEffect(() => {
    document.addEventListener("visibilitychange", look);
    return () => document.removeEventListener("visibilitychange", look);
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
  const [under, setUnder] = useReducer((_: boolean, now: boolean) => now, false);
  useEffect(() => {
    if (covers) return setUnder(true);
    const t = setTimeout(() => setUnder(false), STAYS_MS);
    return () => clearTimeout(t);
  }, [covers]);
  return {
    covers,
    retry,
    here: covers && shown?.frame === at && shown.revision === film.revision,
    canvas: start ? <canvas ref={canvas} className={styles.live} data-live={covers ? "covers" : under ? "under" : "off"} data-way={live.current?.way ?? undefined} aria-hidden /> : null,
  };
}
