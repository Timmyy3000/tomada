import { LogIn, Trash2 } from "lucide-react";
import { Button } from "../../components/Button";
import { MenuItem } from "../../components/Menu";
import { PropertyRow } from "../../components/Section";
import { TextField } from "../../components/TextField";
import { isTheirs, useDraft } from "../../components/useDraft";
import { beyond, unheard, type PlacedScene } from "../../domain/scenes";
import { withLinked } from "../../domain/edits";
import type { Project } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { Fact, Facts, Fold, Head, Main, More, tenths, Why } from "../properties/parts";
import { fitSays, tenth } from "./SceneFace";
import { useScenePicture } from "./useScenePicture";
import css from "./Scenes.module.css";

/** A scene that is selected in the film: into it, its name, and whether the film shows all of it. */
export function SceneProperties({ project, of }: { project: Project; of: PlacedScene }) {
  const api = useEditorApi();
  const { scene, n, clip } = of;
  const { sequence: seq } = project;
  const { fps } = seq;
  const shot = useScenePicture(scene);
  const more = beyond(of);
  const empty = scene.runs === 0;
  const locked = seq.tracks.find((t) => t.id === clip.trackId)?.locked ?? false;
  const shown = `The scene runs ${tenth(scene.runs, fps)}.`;
  return (
    <>
      <Head picture={<span className={css.pic} style={shot ? { backgroundImage: `url("${shot}")` } : undefined} />} name={`${n} ${scene.name}`} detail={`Scene, ${tenths(clip.start, fps)} to ${tenths(clip.start + clip.duration, fps)}`}>
        <More name={scene.name}>
          {!api.getState().unsupported("apartScene") && (
            <MenuItem icon={<></>} reason={locked ? "It’s on a locked track." : empty ? "Nothing is in it yet." : null} onClick={() => void api.getState().takeSceneApart(clip.id)}>
              Take apart
            </MenuItem>
          )}
          <MenuItem icon={<Trash2 size={16} />} danger keys="Del" reason={locked ? "It’s on a locked track." : null} onClick={() => void api.getState().edit({ type: "delete", clipIds: withLinked(seq, [clip.id]) }, `Deleted scene ${n}, ${scene.name}`, `Delete scene ${n}`)}>
            Delete scene
          </MenuItem>
        </More>
      </Head>
      <Main>
        <div className={css.enter}>
          <Button variant="primary" onClick={() => void api.getState().openScene(scene.id, clip.id)}>
            <LogIn size={15} aria-hidden />
            Open scene
          </Button>
        </div>
        <PropertyRow label="Name">
          <NameField key={scene.id} id={scene.id} name={scene.name} />
        </PropertyRow>
        <PropertyRow label="In the film">
          <span className={css.long}>{tenth(clip.duration, fps)}</span>
        </PropertyRow>
        {empty ? (
          <Why>Nothing is in it yet. Its place gets the right length once something is.</Why>
        ) : (
          more !== 0 && (
            <div className={more > 0 ? css.plain : css.warn}>
              <p>{more > 0 ? `${shown} The film shows ${clip.sourceIn ? "" : "the first "}${tenth(clip.duration, fps)}${clip.sourceIn ? " of it" : ""}.` : `${shown} The film keeps ${tenth(clip.duration, fps)} for it and shows nothing in the last ${tenth(more, fps)}.`}</p>
              <Button title={fitSays(more, fps)} disabled={locked} onClick={() => void api.getState().fitScene(clip.id)}>
                Fit to {tenth(clip.duration + more, fps)}
              </Button>
            </div>
          )
        )}
        {unheard(seq, of) && (
          <div className={css.plain}>
            <p>The film shows this scene and doesn’t play its sound.</p>
            <Button disabled={locked} onClick={() => void api.getState().addSceneSound(clip.id)}>
              Add its sound
            </Button>
          </div>
        )}
      </Main>
      <Fold id="inside" title="Inside" state={empty ? "Empty" : scene.layers === 1 ? "1 layer" : `${scene.layers} layers`}>
        <Facts>
          <Fact label="Texts and graphics">{scene.layers || "None"}</Fact>
          <Fact label="Videos and pictures">{scene.clips || "None"}</Fact>
          <Fact label="Sounds">{scene.sounds || "None"}</Fact>
        </Facts>
      </Fold>
    </>
  );
}

function NameField({ id, name }: { id: string; name: string }) {
  const api = useEditorApi();
  const draft = useDraft<string, string>(
    name,
    (text, shown) => (!text.trim() || text.trim() === shown ? null : { value: text.trim() }),
    (to) => api.getState().renameScene(id, to),
  );
  return (
    <TextField
      label="Name"
      value={draft.text ?? name}
      why={draft.why}
      maxLength={60}
      onChange={(e) => draft.type(e.currentTarget.value)}
      onKeyDown={(e) => {
        if (e.key === "Enter" && isTheirs(e)) e.currentTarget.blur();
        if (e.key === "Escape" && isTheirs(e)) draft.drop();
      }}
      onBlur={draft.commit}
    />
  );
}
