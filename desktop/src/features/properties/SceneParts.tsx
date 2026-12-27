import { useEffect, useState } from "react";
import { ChevronRight } from "lucide-react";
import { Button } from "../../components/Button";
import { PropertyRow } from "../../components/Section";
import { Select } from "../../components/Select";
import type { Began } from "../../components/useDraft";
import type { PartSet, ScenePart } from "../../domain/layers";
import type { Id, MediaAsset } from "../../domain/types";
import { useEditorApi } from "../../state/store";
import { Value, Why } from "./parts";
import { ColorField } from "./TextFields";
import styles from "./parts.module.css";

type Set = (part: ScenePart, set: PartSet, began?: Began<string>) => Promise<string | null>;
type Materials = Map<string, { name: string; color: string }[]>;

/** A file from elsewhere can have hundreds. */
const FEW = 8;
/** As its file has it; one without a name goes by its place there (docs/scenes.md of the engine). */
export function materialName(material: string, most = Infinity): string {
  const name = material === "none" ? "Without a name" : material.replace(/^material-(\d+)$/, "Material $1");
  return name.length > most ? `${name.slice(0, most - 1).trimEnd()}…` : name;
}

/** The materials of the models in a scene. Null until the engine has said them, "failed" when it can't. */
function useMaterials(project: Id, layer: Id, parts: readonly ScenePart[]): Materials | "failed" | null {
  const api = useEditorApi();
  const models = parts.flatMap((p) => (p.model ? [`${p.id}:${p.model}`] : [])).join();
  const [said, setSaid] = useState<{ of: string; materials: Materials | "failed" } | null>(null);
  const of = `${project}:${layer}:${models}`;
  useEffect(() => {
    if (!models) return;
    let here = true;
    const say = (materials: Materials | "failed") => here && setSaid({ of, materials });
    void (api.getState().client.sceneMaterials?.(project, layer) ?? Promise.resolve(new Map())).then(say, () => say("failed"));
    return () => {
      here = false;
    };
  }, [api, project, layer, models, of]);
  return said?.of === of ? said.materials : null;
}

/** What is in a 3D scene: each thing opens in place, on the file its surface shows and on its colours. */
export function SceneParts({ label, project, layer, parts, media, fps, disabled, onSet }: { label: string; project: Id; layer: Id; parts: readonly ScenePart[]; media: readonly MediaAsset[]; fps: number; disabled: boolean; onSet: Set }) {
  const [open, setOpen] = useState<string | null>(null);
  const materials = useMaterials(project, layer, parts);
  return (
    <ul className={styles.items} aria-label={label}>
      {parts.map((p) => {
        const on = open === p.id;
        const film = p.video === undefined ? undefined : media.find((m) => m.id === p.video);
        return (
          <li key={p.id}>
            <button type="button" className={styles.item} aria-expanded={on} title={p.name} onClick={() => setOpen(on ? null : p.id!)}>
              <span className={styles.itemName}>{p.name}</span>
              <span className={styles.partSays}>{p.video === undefined ? p.what : (film?.name ?? "Missing file")}</span>
              {/* Under a picture or a video its colour is not what one sees of it. */}
              {p.color && !p.covered && !p.colorMoves && <span className={styles.dot} style={{ background: p.color }} aria-hidden />}
              <ChevronRight size={14} className={styles.turns} aria-hidden />
            </button>
            {on && (
              <div className={styles.partRows}>
                {p.video !== undefined && <VideoRow part={p} video={p.video} film={film} media={media} fps={fps} disabled={disabled} onSet={onSet} />}
                {p.model ? <MaterialRows part={p} materials={materials === "failed" ? "failed" : (materials?.get(p.id!) ?? null)} disabled={disabled} onSet={onSet} /> : p.color && <ColorRow part={p} color={p.color} disabled={disabled} onSet={onSet} />}
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}

function VideoRow({ part, video, film, media, fps, disabled, onSet }: { part: ScenePart; video: Id; film: MediaAsset | undefined; media: readonly MediaAsset[]; fps: number; disabled: boolean; onSet: Set }) {
  // Only what may be looked at: one outside the project's folder waits for its yes in Media.
  const films = media.filter((m) => m.kind === "video" && (m.status === "ready" || m.id === video));
  const options = [...(film ? [] : [{ value: video, label: "Missing file" }]), ...films.map((m) => ({ value: m.id, label: m.name }))];
  const choose = (id: Id) => {
    const next = films.find((m) => m.id === id);
    // One that is over before the place the other began at begins at its beginning.
    void onSet(part, { video: id, ...(next && (part.from ?? 0) >= next.duration / fps ? { again: true as const } : {}) });
  };
  return <PropertyRow label="Video">{disabled ? <Value wide>{film?.name ?? "Missing file"}</Value> : <Select<Id> label={`Video on ${part.name}`} value={video} options={options} onChange={choose} />}</PropertyRow>;
}

function ColorRow({ part, color, disabled, onSet }: { part: ScenePart; color: string; disabled: boolean; onSet: Set }) {
  return (
    <PropertyRow label={part.covered ? "Sides" : "Colour"} title={part.covered ? "Its colour at the sides, and where the picture on it is clear" : undefined}>
      {part.colorMoves ? <Value>Animated</Value> : <ColorField label={`Colour of ${part.name}`} color={color} disabled={disabled} onCommit={(to, began) => onSet(part, { color: to }, began)} />}
    </PropertyRow>
  );
}

function MaterialRows({ part, materials, disabled, onSet }: { part: ScenePart; materials: { name: string; color: string }[] | "failed" | null; disabled: boolean; onSet: Set }) {
  const [all, setAll] = useState(false);
  if (materials === "failed") return <Why>Tomada couldn’t read the materials of this model.</Why>;
  if (!materials) return null;
  const sorted = [...materials].sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
  const shown = all ? sorted : sorted.slice(0, FEW);
  return (
    <>
      {part.colorMoves && (
        <PropertyRow label="Colour">
          <Value>Animated</Value>
        </PropertyRow>
      )}
      {shown.map((m) => {
        const name = materialName(m.name);
        // One's own goes before the whole model's, and that before the file's.
        const color = part.painted?.[m.name] ?? (part.colorMoves ? undefined : part.color) ?? m.color;
        return (
          <PropertyRow key={m.name} wide label={<span className={styles.material}>{name}</span>} title={name}>
            <ColorField label={`Colour of ${name}`} color={color} disabled={disabled} onCommit={(to, began) => onSet(part, { material: m.name, color: to }, began)} />
          </PropertyRow>
        );
      })}
      {sorted.length > shown.length && (
        <Button variant="quiet" className={styles.add} onClick={() => setAll(true)}>
          Show all {sorted.length}
        </Button>
      )}
    </>
  );
}
