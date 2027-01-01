import { useState } from "react";
import { MonitorX, Music, Play, Volume2, VolumeX } from "lucide-react";
import { COMPUTER } from "../../platform";
import { plainError } from "../../adapter/engine/errors";
import type { Unplayable } from "../../adapter/playability";
import { Button } from "../../components/Button";
import { cutOf, spanOf } from "../../domain/transitions";
import type { Clip, Frames, Id, MediaAsset, Transition } from "../../domain/types";
import { useEditorApi, type EditorState } from "../../state/store";
import { MAX_VOICES } from "../../domain/mix";
import { FilmSilent } from "../scenes/HearFilm";
import { MAX_LAYERS, mediaErrorMessage } from "./playback";
import type { useEnginePicture } from "./useEnginePicture";
import styles from "./Viewer.module.css";

/** A file and why this computer can't show or play it. */
export interface Problem {
  asset: MediaAsset;
  problem: Unplayable;
}

/** Over the timeline's picture: what is shown, whether it is still being prepared, and Play preview for a change being tried. */
export function StageLabels({
  previewLabel,
  motionLabel,
  motion,
  motionClip,
  previewCut,
  transitionPreview,
  missing,
  notAllowed,
  loading,
  fps,
  onPlay,
}: {
  previewLabel: string | null | undefined;
  motionLabel: string | undefined;
  motion: EditorState["motionPreview"];
  motionClip: Clip | undefined;
  previewCut: ReturnType<typeof cutOf> | null;
  transitionPreview: Transition | null;
  /** What keeps the engine's picture away, as useEnginePicture says it. */
  missing: ReturnType<typeof useEnginePicture>["missing"];
  notAllowed: boolean;
  loading: boolean;
  fps: number;
  /** Plays from one frame and stops at the other. */
  onPlay: (from: Frames, until: Frames) => void;
}) {
  return (
    <>
      {(previewLabel || previewCut) && <span className={`${styles.tag} ${styles.floatTag}`}>{motionLabel && previewLabel === motionLabel ? motionLabel : `Preview · ${previewLabel || "Dissolve"}`}</span>}
      {missing && !notAllowed && (
        <span className={`${styles.tag} ${styles.preparing}`} role="status" title={typeof missing === "string" ? undefined : missing.message}>
          {missing === "preparing" ? "Preparing preview…" : missing === "exporting" ? "Preview waits for the export" : missing === "away" ? "Preview waits until you’re back in Tomada" : "This part couldn’t be drawn for the preview"}
        </span>
      )}
      {loading && !missing && (
        <span className={`${styles.tag} ${styles.preparing}`} role="status">
          Loading the picture…
        </span>
      )}
      {previewCut && (
        <Button
          className={styles.playPreview}
          onClick={() => {
            // A second ahead of the dissolve, so it is seen coming in; it stops where the dissolve ends.
            const span = spanOf(previewCut, transitionPreview!);
            onPlay(Math.max(0, span.start - fps), span.end);
          }}
        >
          <Play size={14} aria-hidden /> Play preview
        </Button>
      )}
      {motionClip && motion && (
        <Button
          className={styles.playPreview}
          onClick={() => onPlay(motionClip.start + motion.keys[0]!.at, motionClip.start + motion.keys.at(-1)!.at)}
        >
          <Play size={14} aria-hidden /> Play preview
        </Button>
      )}
    </>
  );
}

/** Over the frame: what takes the picture's place, and what the preview leaves out. */
export function FrameMessages({
  source,
  trying,
  projectId,
  notAllowed,
  onAllowed,
  empty,
  failedAsset,
  drawn,
  whole,
  cantShow,
  cantHear,
  hiddenLayers,
  dropped,
  unheard,
}: {
  /** The Source file being shown, undefined on the timeline. */
  source: MediaAsset | undefined;
  /** An effect, a motion or a transition is being tried: only this window's own player draws it, not the engine. */
  trying: boolean;
  projectId: Id;
  /** The project's effect files wait for the person's word. */
  notAllowed: boolean;
  onAllowed: () => void;
  /** Nothing on the timeline yet. */
  empty: boolean;
  /** The file shown or heard now that didn't open. */
  failedAsset: MediaAsset | undefined;
  /** The engine's picture shows or is on its way, so a file this computer can't play is no problem. */
  drawn: boolean;
  /** The engine's picture is the whole of it, captions and every layer. */
  whole: boolean;
  cantShow: Problem | null;
  cantHear: Problem | null;
  /** Picture layers and sounds the preview leaves out. */
  hiddenLayers: number;
  dropped: number;
  /** A sound is here that only the engine plays, and it isn't playing it. */
  unheard: boolean;
}) {
  const api = useEditorApi();
  const engineHasIt = (!!source || trying) && !!api.getState().client.enginePicture;
  return (
    <>
      {source?.kind === "audio" && (
        <div className={styles.placeholder}>
          <Music size={32} aria-hidden />
          <span>{source.name}</span>
        </div>
      )}
      {notAllowed && <AllowEffects projectId={projectId} onAllowed={onAllowed} />}
      {empty && <div className={styles.placeholder}>Nothing on the timeline yet</div>}
      {failedAsset && !cantShow && !drawn && (
        <div className={styles.placeholder} role="status">
          {mediaErrorMessage(failedAsset)}
        </div>
      )}
      {cantShow && (
        <div className={styles.placeholder} role="status" data-unplayable={cantShow.problem.part}>
          <MonitorX size={24} aria-hidden />
          {/* The engine plays it on the timeline; only the file on its own can't be shown. */}
          <strong className={styles.cantTitle}>
            {engineHasIt && trying ? `${cantShow.asset.name} can’t show this before you apply it` : `This ${COMPUTER} can’t play ${cantShow.asset.name}${engineHasIt ? " on its own" : ""}`}
          </strong>
          {!(engineHasIt && trying) && <span>{cantShow.problem.reason}</span>}
          <span>{engineHasIt ? (trying ? "Apply it to see it here and in exports. You can undo it." : "It still plays on the timeline and in exports.") : cantShow.problem.fix}</span>
        </div>
      )}
      {!cantShow && !whole && hiddenLayers > 0 && (
        <div className={styles.cantHear} role="status" data-layers-hidden={hiddenLayers}>
          <span>
            Preview shows the top {MAX_LAYERS} picture layers here. {hiddenLayers} more {hiddenLayers === 1 ? "is" : "are"} in the export.
          </span>
        </div>
      )}
      {!cantShow && !source && !unheard && <FilmSilent className={styles.cantHear} />}
      {!cantShow && !cantHear && !hiddenLayers && unheard && (
        <div className={styles.cantHear} role="status" data-unheard>
          <VolumeX size={14} aria-hidden />
          <span>The sound of a clip can’t be played here. It is in the export.</span>
        </div>
      )}
      {!cantShow && !cantHear && !hiddenLayers && !unheard && dropped > 0 && (
        <div className={styles.cantHear} role="status">
          <Volume2 size={14} aria-hidden />
          <span>
            Preview plays the {MAX_VOICES} loudest sounds here. {dropped} more {dropped === 1 ? "is" : "are"} in the export.
          </span>
        </div>
      )}
      {!cantShow && cantHear && (
        <div className={styles.cantHear} role="status" data-unplayable="sound" title={`${cantHear.problem.reason} ${cantHear.problem.fix}`}>
          <VolumeX size={14} aria-hidden />
          <span>No sound in preview: {cantHear.asset.name}. {cantHear.problem.reason}</span>
        </div>
      )}
    </>
  );
}

/** Effect files that came with the project run only once the person using this computer says so. */
function AllowEffects({ projectId, onAllowed }: { projectId: string; onAllowed: () => void }) {
  const api = useEditorApi();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const allow = async () => {
    setBusy(true);
    setFailed(null);
    try {
      await api.getState().client.allowEffects?.(projectId);
      onAllowed();
    } catch (e) {
      setFailed(plainError(e).text);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className={styles.placeholder} role="status" data-effects-blocked>
      <strong className={styles.cantTitle}>This project uses effects made on another computer</strong>
      <span>Effects are small programs that draw on the picture. They can’t open files or use the internet. Allow them if you trust where this project came from.</span>
      <Button variant="primary" disabled={busy} onClick={() => void allow()}>
        Allow effects
      </Button>
      {failed && <span role="alert">{failed}</span>}
    </div>
  );
}
