import { useEffect, useRef, useState } from "react";
import { ArrowLeft, ChevronDown, Film, Lock } from "lucide-react";
import { Menu } from "../../components/Menu";
import { Popover } from "../../components/Popover";
import { sceneLock, scenesIn, wholeFilm } from "../../domain/scenes";
import { sequenceDuration } from "../../domain/edits";
import { formatCompact } from "../../domain/time";
import { sceneOf } from "../../domain/versions";
import { keyLabel } from "../../platform";
import { useEditor, useEditorApi } from "../../state/store";
import { shortName, useAgentWork } from "../timeline/agentWork";
import type { FilmScene } from "../../domain/types";
import { useScenePicture } from "./useScenePicture";
import css from "./Scenes.module.css";

/**
 * Where one is, the way back and every scene, in one place: the head of the timeline. In the film it says how many scenes
 * there are; in a scene, which one. A film without scenes has nothing here.
 */
export function ScenePlace() {
  const api = useEditorApi();
  const project = useEditor((s) => s.project);
  const naming = useEditor((s) => s.namingScene);
  const [open, setOpen] = useState(false);
  const busy = useAgentWork((s) => (s.quiet || !s.by ? undefined : s.steps[0]?.scene));
  const by = useAgentWork((s) => s.by);
  /** The clip it was entered by. */
  const entered = useEditor((s) => s.sceneClip);
  if (!project) return null;
  const film = wholeFilm(project);
  const scenes = scenesIn(film);
  const here = sceneOf(project.id);
  if (!scenes.length && here === null) return null;
  const at = scenes.find((s) => s.scene.id === here && s.clip.id === entered) ?? scenes.find((s) => s.scene.id === here);
  const name = at?.scene.name ?? film.scenes?.find((s) => s.id === here)?.name ?? "Scene";
  const lock = here === null ? null : sceneLock(film, here);
  const go = (scene: string | null, clip?: string) => () => {
    setOpen(false);
    void api.getState().openScene(scene, clip);
  };
  return (
    <span className={css.place}>
      {here !== null && (
        <button type="button" className={css.back} title={`Back to the film  ${keyLabel("Alt+Up")}`} aria-keyshortcuts="Alt+ArrowUp" onClick={go(null)}>
          <ArrowLeft size={15} strokeWidth={2.2} aria-hidden />
          Film
        </button>
      )}
      {here !== null && naming ? (
        <NameIt n={at?.n} id={here} name={name} />
      ) : (
        <Popover
          open={open}
          onClose={() => setOpen(false)}
          label="Scenes"
          trigger={
            <button type="button" className={css.here} data-popover-trigger aria-haspopup="menu" aria-expanded={open} aria-label={here === null ? undefined : `Scene ${at?.n ?? ""}, ${name}${lock ? ", locked" : ""}`} title={here === null ? "Go to a scene" : (lock ?? name)} onClick={() => setOpen((o) => !o)}>
              {here === null ? <span>{scenes.length === 1 ? "1 scene" : `${scenes.length} scenes`}</span> : <><b>{at?.n}</b><span>{name}</span>{lock && <Lock size={13} aria-label="Locked" />}</>}
              <ChevronDown size={14} aria-hidden />
            </button>
          }
        >
          <Menu label="Scenes" className={css.list}>
            {here !== null && (
              <button type="button" role="menuitem" className={css.film} onClick={go(null)}>
                <Film size={15} aria-hidden />
                <span>The whole film</span>
                <em>{formatCompact(sequenceDuration(film), film.fps)}</em>
              </button>
            )}
            {scenes.map(({ n, scene, clip }) => (
              <button key={clip.id} type="button" role="menuitemradio" aria-checked={clip.id === at?.clip.id} aria-label={`Scene ${n}, ${scene.name}, at ${formatCompact(clip.start, film.fps)}`} className={css.row} onClick={go(scene.id, clip.id)}>
                <b>{n}</b>
                <Shot of={scene} />
                <span>{scene.name}</span>
                {by && busy === scene.id ? <em data-at-work>{shortName(by)}</em> : <em>{formatCompact(clip.start, film.fps)}</em>}
              </button>
            ))}
          </Menu>
        </Popover>
      )}
      <span className={css.rule} />
    </span>
  );
}

function Shot({ of }: { of: FilmScene }) {
  const shot = useScenePicture(of);
  return <i style={shot ? { backgroundImage: `url("${shot}")` } : undefined} />;
}

/** One that was just made waits for its name, and keeps the one it has when none is typed. */
function NameIt({ n, id, name }: { n: number | undefined; id: string; name: string }) {
  const api = useEditorApi();
  const ref = useRef<HTMLInputElement>(null);
  const [text, setText] = useState(name);
  useEffect(() => ref.current?.select(), []);
  const done = (keep: boolean) => {
    api.setState({ namingScene: false });
    if (keep && text.trim() && text.trim() !== name) void api.getState().renameScene(id, text.trim());
  };
  return (
    <label className={css.naming}>
      <b>{n}</b>
      <input
        ref={ref}
        autoFocus
        aria-label="Name of the scene"
        value={text}
        maxLength={60}
        size={Math.max(10, text.length)}
        onChange={(e) => setText(e.currentTarget.value)}
        onBlur={() => done(true)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") done(false);
        }}
      />
    </label>
  );
}
