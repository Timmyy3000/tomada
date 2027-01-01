import type { RefObject } from "react";
import { Ear, VolumeX } from "lucide-react";
import { IconButton } from "../../components/Button";
import { clipName } from "../../domain/clips";
import { filmHere, filmVoice } from "../../domain/scenes";
import { Playhead } from "../timeline/Ruler";
import { RULER_HEIGHT, timeToX } from "../timeline/timelineMath";
import type { Project } from "../../domain/types";
import { useEditor, useEditorApi, type EditorStore } from "../../state/store";
import { Waveform } from "../timeline/Waveform";
import css from "./Scenes.module.css";

/** Where the film shows the open scene, when it can be heard there; null in the film itself. */
export const placeHere = (s: Pick<EditorStore, "project" | "sceneClip" | "client">) => (s.project && s.client.previewFilm ? filmHere(s.project, s.sceneClip) : null);
/** The same while "Hear the film" is on. */
export const heardHere = (s: Pick<EditorStore, "project" | "sceneClip" | "client" | "hearFilm">) => (s.hearFilm ? placeHere(s) : null);

/** Beside the loudspeaker, in a scene: what the film plays there, in place of the scene's own sound. */
export function HearFilm() {
  const api = useEditorApi();
  const can = useEditor((s) => placeHere(s) !== null);
  const on = useEditor((s) => s.hearFilm);
  if (!can) return null;
  return (
    <IconButton label="Hear the film" title={on ? "Hear the scene’s own sound again" : "Hear the film: what it plays at this place, with the voice and the music"} aria-pressed={on} onClick={() => api.getState().setHearFilm(!on)}>
      <Ear size={17} />
    </IconButton>
  );
}

/** Said over the picture where the film doesn't show this part of the scene: nothing plays there. */
export function FilmSilent({ className }: { className?: string | undefined }) {
  const out = useEditor((s) => {
    const place = heardHere(s);
    return !!place && (s.frame < place.from || s.frame >= place.to);
  });
  if (!out) return null;
  return (
    <div className={className} role="status" data-film-silent>
      <VolumeX size={14} aria-hidden />
      <span>The film doesn’t show this part of the scene, so there is nothing to hear.</span>
    </div>
  );
}

export const FILM_ROW = 34;

/** The film's voice under the ruler while the film is heard: to look at, and nothing else. */
export function FilmRow({ project, ppf, width, headerWidth, scroller }: { project: Project; scroller: RefObject<HTMLElement | null>; ppf: number; width: number; headerWidth: number }) {
  const place = useEditor(heardHere);
  const { fps } = project.sequence;
  return (
    <div className={css.filmRow} style={{ top: RULER_HEIGHT, height: FILM_ROW }} role="img" aria-label="The voice in the film at this place. Only to look at.">
      <span className={css.filmHead} style={{ width: headerWidth }}>
        Film
      </span>
      <div className={css.filmLane} style={{ left: headerWidth, width }}>
        {place &&
          filmVoice(project.film!, place).map((c) => {
            const [left, wide] = [timeToX(c.start, ppf), timeToX(c.duration, ppf)];
            return (
              <span key={c.id} style={{ left, width: wide }}>
                <Waveform asset={project.media.find((m) => m.id === c.assetId)} sourceIn={c.sourceIn} width={wide} ppf={ppf} fps={fps} height={FILM_ROW} top={wide > 60 ? 13 : 3} />
                {wide > 60 && <em>{clipName(project.media, c, "Voice")}</em>}
              </span>
            );
          })}
      </div>
      <Playhead heads={headerWidth} ppf={ppf} scroller={scroller} style={{ top: 0, height: FILM_ROW + 4 }} aria-hidden />
    </div>
  );
}
