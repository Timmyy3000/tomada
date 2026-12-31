import { useCallback, useContext, useEffect, useState, type PointerEvent as ReactPointerEvent } from "react";
import { Captions, Eye, EyeOff, Lock } from "lucide-react";
import { MenuItem } from "../../components/Menu";
import { PointerReadout } from "../../components/PointerReadout";
import { clampCueEdge, cuesOf, formatTenths } from "../../domain/captions";
import { formatCompact } from "../../domain/time";
import type { Cue, Frames, Id, Sequence } from "../../domain/types";
import { useEditor, useEditorApi } from "../../state/store";
import { PieceLit } from "./AgentMarks";
import { useLit } from "./agentWork";
import { heldBy } from "../../domain/layers";
import { partIn } from "../../domain/parts";
import { byHow, clock } from "./names";
import { PartHandsContext } from "./PartsRow";
import { PlacedMenu, underHead, type MenuPlace } from "./PlacedMenu";
import { timeToX } from "./timelineMath";
import styles from "./Timeline.module.css";
import cc from "./CaptionLane.module.css";

/** The captions row's height. */
export const CC_LANE = 24;

/** Narrower than this a caption shows no words: a letter and three dots say nothing, and a long film would be full of them. */
const WORDS_PX = 30;

type EdgeDrag = { id: Id; edge: "start" | "end"; x0: number; from: Frames; at: Frames; x: number; y: number };

/**
 * 18C/18E: the captions as a lane above the tracks. A click selects a cue and seeks to it; dragging an edge
 * moves that edge on whole frames, shows its time, and commits once on release. Neighbours and the sound stay put.
 */
export function CaptionLane({ seq, top, ppf, width, headerWidth, by = null }: { seq: Sequence; top: number; ppf: number; width: number; headerWidth: number; /** The part in the hand, and how far it is. */ by?: { path: string; by: Frames } | null }) {
  const api = useEditorApi();
  const hands = useContext(PartHandsContext);
  const selectedPart = useEditor((s) => s.selectedPart);
  const openedPart = useEditor((s) => s.openedPart);
  const selected = useEditor((s) => s.selectedCueId);
  const picking = useEditor((s) => s.picking !== null);
  const [drag, setDrag] = useState<EdgeDrag | null>(null);
  const [menu, setMenu] = useState<{ at: MenuPlace; anchor: HTMLElement } | null>(null);
  const closeMenu = useCallback(() => setMenu(null), []);
  const track = seq.captions!;
  const State = track.locked ? Lock : track.hidden ? EyeOff : Eye;
  const verb = track.locked ? "Unlock" : track.hidden ? "Show" : "Hide";
  const cues = cuesOf(seq);
  const fps = seq.fps;

  useEffect(() => {
    if (!drag) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setDrag(null);
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [drag !== null]); // eslint-disable-line react-hooks/exhaustive-deps

  const toggle = (key: "hidden" | "locked") => {
    const on = !track[key];
    const [label, undo] =
      key === "hidden" ? (on ? ["Hid captions", "Hide captions"] : ["Showed captions", "Show captions"]) : on ? ["Locked captions", "Lock captions"] : ["Unlocked captions", "Unlock captions"];
    void api.getState().edit({ type: "captionTrack", patch: { [key]: on } }, label, undo);
  };
  const select = (c: Cue) => {
    if (picking) return api.getState().completePick({ kind: "captions", cueId: c.id, label: c.text, start: c.start, end: c.end });
    api.getState().selectCue(c.id);
    api.getState().seek(c.start);
  };
  const grab = (e: ReactPointerEvent, c: Cue, edge: "start" | "end") => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    setDrag({ id: c.id, edge, x0: e.clientX, from: c[edge], at: c[edge], x: e.clientX, y: e.clientY });
  };
  const move = (e: ReactPointerEvent) => {
    if (!drag) return;
    setDrag({ ...drag, x: e.clientX, y: e.clientY, at: clampCueEdge(cues, drag.id, drag.edge, drag.from + (e.clientX - drag.x0) / ppf) });
  };
  const drop = () => {
    if (!drag) return;
    setDrag(null);
    if (drag.at === drag.from) return;
    void api.getState().edit({ type: "cueTime", cueId: drag.id, [drag.edge]: drag.at }, `Moved the caption ${drag.edge} to ${formatTenths(drag.at, fps)}`, "Move caption edge");
  };

  return (
    <div className={styles.row} style={{ top, height: CC_LANE }} data-captions="" data-locked={track.locked || undefined}>
      <div className={styles.header} style={{ height: CC_LANE, width: headerWidth }} data-head>
        <button
          type="button"
          className={styles.kind}
          aria-label={picking ? "Pick all captions" : "Captions row"}
          title={picking ? "Pick all captions" : "Captions. Click for its menu."}
          aria-haspopup={picking ? undefined : "menu"}
          aria-expanded={picking ? undefined : !!menu}
          onClick={(e) => {
            if (picking) return api.getState().completePick({ kind: "captions", label: "Captions", start: cues[0]?.start ?? 0, end: cues.at(-1)?.end ?? 0 });
            setMenu(menu ? null : { at: underHead(e.currentTarget), anchor: e.currentTarget });
          }}
        >
          <Captions size={15} aria-hidden />
        </button>
        <button type="button" className={styles.state} data-slot="state" aria-label={`${verb} captions`} title={`${verb} captions`} aria-pressed={!!(track.locked || track.hidden)} onClick={() => toggle(track.locked ? "locked" : "hidden")}>
          <State size={15} aria-hidden />
        </button>
        {menu && (
          <PlacedMenu label="Captions row" at={menu.at} anchor={menu.anchor} width={236} onClose={closeMenu}>
            {(["hidden", "locked"] as const).map((key) => (
              <MenuItem
                key={key}
                onClick={() => {
                  closeMenu();
                  menu.anchor.focus();
                  toggle(key);
                }}
              >
                {key === "hidden" ? (track.hidden ? "Show" : "Hide") : track.locked ? "Unlock" : "Lock"}
              </MenuItem>
            ))}
          </PlacedMenu>
        )}
      </div>
      <div className={styles.lane} style={{ left: headerWidth, width }} role="group" aria-label="Captions lane" data-dim={track.hidden || undefined}>
        {cues.map((c) => {
          const part = partIn(seq, c.group)?.path;
          const closed = part !== undefined && part !== openedPart && !picking ? part : null;
          const carried = by && by.path === part ? by.by : 0;
          const start = (drag?.id === c.id && drag.edge === "start" ? drag.at : c.start) + carried;
          const end = (drag?.id === c.id && drag.edge === "end" ? drag.at : c.end) + carried;
          const width = Math.max(4, timeToX(end - start, ppf) - 2);
          const chosen = selected === c.id || (part !== undefined && part === selectedPart);
          const away = heldBy(seq.layerGroups, c.group, "hidden") || (openedPart !== null && part !== openedPart);
          return (
            <div key={c.id} data-cue={c.id} className={cc.cue} style={{ left: timeToX(start, ppf), width }} data-selected={chosen || undefined} data-part={part !== undefined || undefined} data-away={away || undefined}>
              <button type="button" className={cc.body} aria-label={`${picking ? "Pick caption" : "Caption"} ${formatCompact(c.start, fps)}, ${c.text}`} aria-pressed={chosen} onClick={() => (closed !== null ? api.getState().selectPart(closed) : select(c))} onPointerDown={closed !== null ? (e) => hands.current.down(e, closed) : undefined} onDoubleClick={closed !== null ? () => hands.current.open(closed, () => select(c)) : undefined} onContextMenu={closed !== null ? (e) => (e.preventDefault(), hands.current.menu(e, closed)) : undefined}>
                <CueLit id={c.id} width={width} ppf={ppf} />
                {width >= WORDS_PX && <span>{c.text}</span>}
              </button>
              {!track.locked &&
                !picking &&
                closed === null &&
                (["start", "end"] as const).map((edge) => (
                  <span
                    key={edge}
                    className={cc.edge}
                    data-edge={edge}
                    aria-hidden
                    onPointerDown={(e) => grab(e, c, edge)}
                    onPointerMove={move}
                    onPointerUp={drop}
                    onPointerCancel={() => setDrag(null)}
                  />
                ))}
            </div>
          );
        })}
        {drag && <span className={cc.line} style={{ left: timeToX(drag.at, ppf) }} aria-hidden />}
        {drag && (
          <PointerReadout x={drag.x} y={drag.y} detail={drag.at === drag.from ? undefined : byHow(drag.at - drag.from, fps)}>
            {drag.edge === "start" ? "Starts" : "Ends"} {clock(drag.at, fps)}
          </PointerReadout>
        )}
      </div>
    </div>
  );
}

function CueLit({ id, width, ppf }: { id: Id; width: number; ppf: number }) {
  const lit = useLit(id);
  return lit && <PieceLit lit={lit} width={width} ppf={ppf} />;
}
