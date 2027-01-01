import { useCallback, useRef, useState, type KeyboardEvent } from "react";
import { ChevronRight } from "lucide-react";
import { MenuHeading, MenuItem, MenuSeparator } from "../../components/Menu";
import { beyond, scenesIn, unheard } from "../../domain/scenes";
import { sceneOf } from "../../domain/versions";
import { fitSays, tenth } from "../scenes/SceneFace";
import { clipName } from "../../domain/clips";
import { clipEnd } from "../../domain/edits";
import { backwards, holds, percent, speedRange, varies } from "../../domain/speed";
import { useEditor, useEditorApi } from "../../state/store";
import { showInProperties } from "../properties/parts";
import { timelineCommands } from "./commands";
import { groupChosen } from "./partEdits";
import { PlacedMenu, type MenuPlace } from "./PlacedMenu";
import { holdAt, isAt, setSpeed, speedTarget, turn, usePush } from "./speedEdits";
import styles from "./TrackMenu.module.css";

/** What is done to the selected clips, where they were clicked with the right button. */
export function ClipMenu({ at, back, onClose }: { at: MenuPlace; /** What has the focus after. */ back: HTMLElement; onClose: () => void }) {
  const api = useEditorApi();
  const ids = useEditor((s) => s.selectedClipIds);
  const project = useEditor((s) => s.project);
  const frame = useEditor((s) => s.frame);
  const row = useRef<HTMLDivElement>(null);
  const [speeds, setSpeeds] = useState<(MenuPlace & { from: HTMLElement }) | null>(null);
  const clip = speedTarget(api, ids);
  const held = new Set(project?.sequence.tracks.filter((t) => t.locked).map((t) => t.id));
  const locked = project?.sequence.clips.filter((c) => ids.includes(c.id)).map((c) => held.has(c.trackId)) ?? [];
  const run = (f: () => unknown) => () => {
    onClose();
    back.focus();
    void f();
  };
  const openSpeeds = () => {
    const from = row.current!.querySelector("button")!;
    const r = from.getBoundingClientRect();
    setSpeeds({ x: r.right + 11, y: r.top - 7, from });
  };
  const closeSpeeds = useCallback(() => {
    setSpeeds(null);
    row.current?.querySelector("button")?.focus();
  }, []);
  const name = clip && project ? clipName(project.media, clip, "Clip") : "";
  const { push } = usePush.getState();
  const told = (edit: () => Promise<string | null>) => run(() => edit().then((no) => no && api.getState().notify(no)));
  const still = clip && holds(clip) ? "This frame stands still. Its length is in Properties." : null;
  const fixed = still ?? (clip && varies(clip) ? "Its speed changes on the way. Ask the chat to change it." : null);
  const picture = clip && project?.sequence.tracks.find((t) => t.id === clip.trackId)?.ref.startsWith("V");
  const several = new Set(project?.sequence.clips.filter((c) => ids.includes(c.id)).map((c) => c.linkId ?? c.id)).size > 1;
  const why = locked.some(Boolean) ? "It’s on a locked track." : null;
  // As the key does: what isn’t locked goes.
  const none = locked.length > 0 && locked.every(Boolean) ? "It’s on a locked track." : null;
  const makes = !!project && sceneOf(project.id) === null && !api.getState().unsupported("makeScene");
  const placed = project && scenesIn(project.sequence).find((s) => ids.includes(s.clip.id));
  // A scene has a menu of its own: what a clip of a file can do, it can't.
  if (project && placed && new Set(project.sequence.clips.filter((c) => ids.includes(c.id)).map((c) => c.linkId ?? c.id)).size === 1) {
    const { scene, clip: shown, n } = placed;
    const more = beyond(placed);
    const { fps } = project.sequence;
    return (
      <PlacedMenu label={`Scene ${n}`} at={at} width={248} first onClose={onClose}>
        <MenuHeading>{`Scene ${n}, ${scene.name}`}</MenuHeading>
        <MenuItem keys="Enter" onClick={run(() => api.getState().openScene(scene.id, shown.id))}>
          Open scene
        </MenuItem>
        {scene.runs > 0 && more !== 0 && (
          <MenuItem reason={why} title={fitSays(more, fps)} onClick={run(() => api.getState().fitScene(shown.id))}>
            {`Fit to ${tenth(shown.duration + more, fps)}`}
          </MenuItem>
        )}
        {unheard(project.sequence, placed) && (
          <MenuItem reason={why} onClick={run(() => api.getState().addSceneSound(shown.id))}>
            Add its sound
          </MenuItem>
        )}
        {!api.getState().unsupported("apartScene") && (
          <MenuItem reason={why ?? (scene.runs === 0 ? "Nothing is in it yet." : null)} onClick={run(() => api.getState().takeSceneApart(shown.id))}>
            Take apart
          </MenuItem>
        )}
        <MenuSeparator />
        <MenuItem keys="Ctrl+K" onClick={run(() => timelineCommands.split?.())}>
          Split at playhead
        </MenuItem>
        <MenuItem keys="Shift+Del" reason={why} onClick={run(() => timelineCommands.rippleDelete?.())}>
          Delete, close the gap
        </MenuItem>
        <MenuItem keys="Del" danger reason={none} onClick={run(() => timelineCommands.delete?.())}>
          Delete scene
        </MenuItem>
      </PlacedMenu>
    );
  }
  return (
    <>
      <PlacedMenu
        label="Clip"
        at={at}
        width={248}
        first
        onClose={onClose}
        onKeyDown={(e: KeyboardEvent) => {
          if (e.key !== "ArrowRight" || why || !row.current?.contains(document.activeElement)) return;
          e.preventDefault();
          e.stopPropagation();
          openSpeeds();
        }}
      >
        <MenuItem keys="Ctrl+K" onClick={run(() => timelineCommands.split?.())}>
          Split at playhead
        </MenuItem>
        <MenuItem keys="Q" onClick={run(() => timelineCommands.trimStart?.())}>
          Trim start to playhead
        </MenuItem>
        <MenuItem keys="W" onClick={run(() => timelineCommands.trimEnd?.())}>
          Trim end to playhead
        </MenuItem>
        {clip && !api.getState().unsupported("speed") && (
          <>
            <MenuSeparator />
            <div ref={row} className={styles.roles}>
              <MenuItem
                aria-haspopup="menu"
                aria-expanded={!!speeds}
                reason={why}
                detail={
                  <span className={styles.more}>
                    {holds(clip) ? "Held" : varies(clip) ? speedRange(clip, "–") : `${percent(clip)}%`}
                    <ChevronRight size={14} aria-hidden />
                  </span>
                }
                onClick={openSpeeds}
              >
                Speed
              </MenuItem>
            </div>
          </>
        )}
        {((several && !api.getState().unsupported("group")) || makes) && <MenuSeparator />}
        {several && !api.getState().unsupported("group") && (
          <MenuItem keys="Ctrl+G" onClick={run(() => groupChosen(api))}>
            Group
          </MenuItem>
        )}
        {makes && (
          <MenuItem keys="Ctrl+Alt+G" onClick={run(() => api.getState().makeScene())}>
            Make a scene
          </MenuItem>
        )}
        <MenuSeparator />
        <MenuItem keys="Shift+Del" reason={why} onClick={run(() => timelineCommands.rippleDelete?.())}>
          Delete, close the gap
        </MenuItem>
        <MenuItem keys="Del" danger reason={none} onClick={run(() => timelineCommands.delete?.())}>
          Delete
        </MenuItem>
      </PlacedMenu>
      {speeds && clip && (
        <PlacedMenu
          label="Speed"
          at={speeds}
          anchor={speeds.from}
          width={208}
          onClose={closeSpeeds}
          onKeyDown={(e) => {
            if (e.key !== "ArrowLeft") return;
            e.preventDefault();
            e.stopPropagation();
            closeSpeeds();
          }}
        >
          {(
            [
              [50, "Half speed"],
              [100, "Normal speed"],
              [200, "Double speed"],
            ] as const
          ).map(([to, label]) => (
            <MenuItem key={to} radio checked={isAt(clip, to)} reason={fixed} onClick={told(() => setSpeed(api, clip, name, to, push))}>
              {label}
            </MenuItem>
          ))}
          <MenuItem icon={<></>} onClick={run(() => showInProperties("speed"))}>
            Another speed…
          </MenuItem>
          <MenuSeparator />
          <MenuItem checked={backwards(clip)} reason={fixed} onClick={told(() => turn(api, clip, name, push))}>
            Play backwards
          </MenuItem>
          {picture && (
            <MenuItem
              icon={<></>}
              reason={still ?? (frame > clip.start && frame < clipEnd(clip) ? null : "Move the playhead onto this clip first.")}
              onClick={told(() => holdAt(api, clip, name))}
            >
              Hold this frame
            </MenuItem>
          )}
        </PlacedMenu>
      )}
    </>
  );
}
