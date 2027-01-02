import { useEffect, useReducer, useRef, type RefObject } from "react";
import type { StoreApi } from "zustand";
import type { Id, Project } from "../../domain/types";
import { sequenceDuration } from "../../domain/edits";
import { heard, heardByEngine } from "../../domain/mix";
import type { FilmPlace } from "../../domain/scenes";
import { note } from "../../adapter/host/note";
import type { EditorStore } from "../../state/store";
import { pageHeard, pageSilentFrom, reopenAt, scheduledRoute, setTrackMetersUnavailable } from "./mixer";
import { sampleOfFrame, Scheduler } from "./scheduler";

/** Paint is about one display frame after the callback that draws it (ms). */
export const PAINT_AHEAD_MS = 1000 / 60;
/** The page's players are paused this long after the engine's mix came in (ms): faded out by then. */
const OVERLAP_MS = 20;
/** Further apart than this, in frames, the playhead was moved while the mix was on its way. */
const MOVED = 4;

/** Debug build for the 0046 gate: a one-shot PCM capture (capture/). Compiled out otherwise. */
const CAPTURE = import.meta.env.VITE_PCM_CAPTURE === "1";

/** A playhead still this long has settled (ms); the seconds after it are warmed. */
const SETTLE_MS = 250;
const WARM_SETTLED_S = 3;
import { trace } from "./trace";

/*
 * Scheduled preview audio behind a switch (decisions 0046, 0047). Off by default: preview sound plays through media
 * elements as before. On (`localStorage["tomada.scheduledAudio"] = "1"`, or a build with VITE_SCHEDULED_AUDIO=1):
 * the timeline's sound comes mixed from the engine, and the picture follows it. Source preview and reverse play
 * keep their element behaviour. Whatever the switch says, a film with a heard clip that a media element can't play
 * (a scene, at another speed, made from a recipe, with effects on its sound) plays this way.
 */
export function scheduledAudioSwitch(): boolean {
  if (import.meta.env.VITE_SCHEDULED_AUDIO === "1") return true;
  try {
    return globalThis.localStorage?.getItem("tomada.scheduledAudio") === "1";
  } catch {
    return false;
  }
}

/** The engine tracks to hear: undefined for every one, the heard ones when some are soloed or hidden, [] for none. */
export function heardTracks(project: Project): Id[] | undefined {
  // Engine sound tracks are A1, A2, … (adapter/engine/mapping trackId).
  const sound = project.sequence.tracks.filter((t) => /^A\d+$/.test(t.id));
  const on = sound.filter((t) => heard(project.sequence, t.id)).map((t) => t.id);
  // Stored mutes the engine applies itself; only what this app holds locally (solo, hidden) needs naming.
  const unmuted = sound.filter((t) => !t.muted);
  return on.length === unmuted.length ? undefined : on;
}

/** What is heard of the open project: itself, or the film around it at `film`. */
function soundOf(api: StoreApi<EditorStore>, project: Project, film: FilmPlace | null, tracks: Id[] | undefined) {
  const { client } = api.getState();
  return (film ? client.previewFilm?.(project.id, film, tracks) : client.previewAudio?.(project.id, tracks)) ?? null;
}

/** What the playback clock asks while scheduled sound plays. */
export interface AudioDriver {
  /** The frame whose sound is at the speaker when `paintMs` is seen; null when not driving. */
  frameAt(paintMs: number): number | null;
  /** The playhead moved by the user (a seek) while playing: start again from there. */
  seek(frame: number): void;
  /** Whether the first sample of this start has been heard. */
  heard(paintMs: number): boolean;
  /** Whether the sound is held in an underrun's gap. */
  stalled(paintMs: number): boolean;
  /** Not started yet: the clock starts it on its next tick. */
  fresh: boolean;
}

/**
 * Whether the timeline plays through the scheduler here: the switch is on or the film needs it, the client can, and the one context
 * runs (or can be made to run) at the project's sample rate. Once `playing` this way it stays so until playback stops:
 * the clip that needed it can be muted or taken out meanwhile, and the rest must not change over to elements for that.
 */
export function useScheduledRoute(api: StoreApi<EditorStore>, project: Project, isSource: boolean, playing: boolean, film: FilmPlace | null = null, canHearFilm = false): boolean {
  const stays = useRef(false);
  const must = !isSource && (!!film || (playing && stays.current) || heardByEngine(project.sequence));
  const r = must || (!isSource && scheduledAudioSwitch()) ? api.getState().client.previewAudio?.(project.id) : null;
  const rate = r?.pin.rate;
  const can = rate !== undefined && !!scheduledRoute(rate);
  stays.current = playing && can;
  // The sound may have begun at the speakers' own rate, before there was such a clip.
  useEffect(() => {
    if (must && rate !== undefined && !can) reopenAt(rate);
  }, [must, rate, can]);
  // Where the film can be heard, the speakers run at its rate before Play: later that would be a hole in the sound.
  useEffect(() => {
    const own = canHearFilm && !playing ? api.getState().client.previewAudio?.(project.id)?.pin.rate : undefined;
    if (own !== undefined && !scheduledRoute(own)) reopenAt(own);
  }, [api, canHearFilm, playing, project.id]);
  return can;
}

/**
 * While it plays through the page and then has to be the engine's (the first "Hear the film", an edit that needs it), both
 * go on side by side until the engine's mix is there: a hole would be heard. `beside`: how to say that it is; null when
 * the page plays alone or not at all. A play that is the engine's from its start has none.
 */
export function useBeside(forward: boolean, scheduled: boolean): (() => void) | null {
  const page = useRef<"no" | "alone" | "beside">("no");
  const [, again] = useReducer((n: number) => n + 1, 0);
  const done = useRef(() => {
    page.current = "no";
    again();
  });
  if (!forward) page.current = "no";
  else if (!scheduled) page.current = "alone";
  else if (page.current === "alone") page.current = "beside";
  return page.current === "beside" ? done.current : null;
}

/**
 * Drives scheduled sound while `active` (playing forward on the timeline, on the scheduled route). A change to the
 * project (an edit, a live refresh, a solo) doesn't stop it: the scheduler goes over to the new mix when it is there,
 * and leaves the sound alone when it is the same (Scheduler.change). Only a seek starts it again.
 * `primed` resolves when the picture at the playhead has presented.
 */
export function useScheduledAudio(
  api: StoreApi<EditorStore>,
  project: Project,
  active: boolean,
  muted: boolean,
  primed: () => Promise<unknown>,
  /** On the scheduled route at all: the preview engine opens, and warms where the playhead settles. */
  enabled: boolean,
  frame: number,
  /** "Hear the film" is on: where it shows the open scene. */
  film: FilmPlace | null = null,
  /** The page plays until this is called (useBeside). */
  beside: (() => void) | null = null,
): RefObject<AudioDriver | null> {
  const driver = useRef<AudioDriver | null>(null);
  const scheduler = useRef<Scheduler | null>(null);
  const tracks = heardTracks(film ? { ...project, sequence: project.film! } : project);
  const tracksKey = `${film ? "film " : ""}${tracks === undefined ? "all" : tracks.join(",")}`;
  /** Those of the project as it is now, for a start later in the play. */
  const latest = useRef({ film, tracks });
  latest.current = { film, tracks };
  const besides = useRef(beside);
  besides.current = beside;

  useEffect(() => {
    if (!active) return;
    // As the project is now, whenever it is asked.
    const sound = () => soundOf(api, project, latest.current.film, latest.current.tracks);
    const r = sound();
    const route = r && scheduledRoute(r.pin.rate);
    if (!r || !route) return;
    if (route.ctx.state === "suspended") void route.ctx.resume().catch(() => {});
    const joining = besides.current;
    if (!joining) setTrackMetersUnavailable(true);
    // A scheduler outlives a pause; after an output change its context is closed, so the next play makes a new one.
    if (scheduler.current?.ctx !== route.ctx) scheduler.current = new Scheduler(route.ctx, route.sum, r.engine, () => {});
    const s = scheduler.current;
    // A window that can't be had stops playback where the sound stopped, and says why.
    const stopWith = (e: unknown) => {
      trace("underrun", null, { error: String((e as Error)?.message ?? e) });
      api.getState().notify("Playback stopped: Tomada couldn’t get the sound for this point. Press Play to try again.");
      api.getState().setPlaying(false);
    };
    s.onError = stopWith;
    // The playback clock starts it on its first tick, and again at each seek.
    let plays = 0;
    const play = (frame: number) => {
      plays++;
      const pin = sound()?.pin ?? r.pin;
      if (!CAPTURE) return s.start(pin, frame, primed());
      // The tap goes in before T0 is chosen; a seek after the first start discards the capture.
      const first = plays === 1;
      void import("./capture/capture").then(async (cap) => {
        if (!first) cap.discard("the playhead moved.");
        else if (cap.armed()) await cap.attach(route);
        s.start(pin, frame, primed());
      });
    };
    const own: AudioDriver = { frameAt: (ms) => s.frameAt(ms), seek: play, heard: (ms) => s.heard(ms), stalled: (ms) => s.stalled(ms), fresh: true };
    let leave = () => {};
    if (!joining) driver.current = own;
    else {
      let turn = 0;
      let timer: ReturnType<typeof setTimeout> | undefined;
      let silenced = false;
      // By the playhead, which the page's players follow: as it comes to a frame, that frame's first sample is heard.
      const join = async (frame: number) => {
        const mine = ++turn;
        clearTimeout(timer);
        // Moved just as it was to change over: the page plays on from there.
        if (silenced) pageHeard();
        silenced = false;
        const pin = sound()?.pin ?? r.pin;
        const when = await s.join(pin, s.outputTime(performance.now() + PAINT_AHEAD_MS), sampleOfFrame(frame, pin));
        if (when === null || mine !== turn) return;
        pageSilentFrom(when);
        silenced = true;
        timer = setTimeout(
          () => {
            leave();
            setTrackMetersUnavailable(true);
            own.fresh = false;
            driver.current = own;
            joining();
          },
          Math.max(0, when - route.ctx.currentTime) * 1000 + OVERLAP_MS,
        );
      };
      const stop = api.subscribe((now, before) => {
        if (now.frame === before.frame) return;
        if (!turn || Math.abs((s.frameAt(performance.now() + PAINT_AHEAD_MS) ?? now.frame) - now.frame) > MOVED) void join(now.frame);
      });
      leave = () => (stop(), clearTimeout(timer), void turn++);
    }
    return () => {
      leave();
      driver.current = null;
      const ended = s.ended(performance.now());
      const run = s.firstRun;
      const stats = s.stats;
      // A stall in the picture without a late one here is the page's or the sound output's, not the engine's.
      if (stats.windows.length) note(`sound from the engine: ${stats.windows.length} windows, ${stats.underruns} late, the closest ${Math.round(stats.minLead * 1000)} ms ahead`);
      if (CAPTURE) {
        void import("./capture/capture").then((cap) =>
          ended && run ? cap.finish({ t0: run.t0, s0: run.s0, stats, build: import.meta.env.MODE, pin: r.pin }) : cap.discard("playback stopped before the end."),
        );
      }
      const resume = s.stop();
      // Paused: the playhead stays on the first sample not heard.
      const { playing, frame, project: now } = api.getState();
      // The clock goes on past the last sound, and by a moment past the end.
      const end = now ? sequenceDuration(now.sequence) : Infinity;
      // At its end the film stays: the last frame is shown a moment before it is heard, and Play from there would play only that.
      // Another film, version or scene that opened meanwhile has its own place: this is a time of the one that played.
      if (resume !== null && !playing && now?.id === project.id && frame < end) api.setState({ frame: Math.min(resume, end) });
      setTrackMetersUnavailable(false);
      if (joining) pageHeard();
    };
  }, [api, active, project.id]);

  // Edited, refreshed, or other tracks heard, while it plays. Right after Play there is nothing to change yet.
  useEffect(() => {
    if (!active) return;
    const r = soundOf(api, project, latest.current.film, latest.current.tracks);
    if (r && scheduler.current?.change(r.pin) && CAPTURE) void import("./capture/capture").then((cap) => cap.discard("the project changed."));
  }, [api, active, project, tracksKey, film]);

  useEffect(() => {
    if (!active) return;
    const r = api.getState().client.previewAudio?.(project.id);
    const route = r && scheduledRoute(r.pin.rate);
    if (route) route.monitor.gain.value = muted ? 0 : 1;
  }, [api, active, muted, project.id]);

  // Not playing: open the preview engine, and warm the 3 s after where the playhead settles.
  useEffect(() => {
    if (!enabled || active) return;
    const t = setTimeout(() => {
      const r = soundOf(api, project, film, tracks);
      if (!r || r.pin.total === 0) return;
      void r.engine.prewarm(r.pin, Math.min(sampleOfFrame(frame, r.pin), r.pin.total - 1), WARM_SETTLED_S * r.pin.rate).catch(() => {});
    }, SETTLE_MS);
    return () => clearTimeout(t);
  }, [api, enabled, active, frame, project, tracksKey, film]);

  // The project closes: its preview engine goes with it.
  useEffect(
    () => () => {
      scheduler.current?.stop();
    },
    [],
  );
  return driver;
}
