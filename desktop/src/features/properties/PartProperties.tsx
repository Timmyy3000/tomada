import { Captions, Group, Trash2 } from "lucide-react";
import { LayerIcon, mainly, whatMainly } from "../../components/LayerIcon";
import { Button } from "../../components/Button";
import { MenuItem } from "../../components/Menu";
import { PropertyRow } from "../../components/Section";
import { Switch } from "../../components/Switch";
import { TextField } from "../../components/TextField";
import { isTheirs, useDraft } from "../../components/useDraft";
import { clipName } from "../../domain/clips";
import { withLinked } from "../../domain/edits";
import { groupsOf } from "../../domain/layers";
import { nameProblem, type Part } from "../../domain/parts";
import type { Project, Sequence } from "../../domain/types";
import { keyLabel } from "../../platform";
import { useEditorApi } from "../../state/store";
import { removePart, renamePart, setPart, takeApart } from "../timeline/partEdits";
import { clipKind } from "./ClipProperties";
import { FollowsRow } from "./FollowsRow";
import { Fold, Head, Item, Items, Main, More, tenths } from "./parts";

/** A part of the film as one: its name, whether it shows and can change, and what is in it. */
export function PartProperties({ project, part }: { project: Project; part: Part }) {
  const api = useEditorApi();
  const { sequence: seq, media } = project;
  const { path } = part;
  const go = (select: () => void) => () => {
    api.getState().openPart(path);
    select();
  };
  const order = new Map(seq.tracks.map((t, i) => [t.id, i]));
  // The picture stands for its sound.
  const clips = [...part.clips]
    .sort((a, b) => (order.get(a.trackId) ?? 0) - (order.get(b.trackId) ?? 0))
    .filter((c, i, all) => c.linkId === undefined || all.findIndex((x) => x.linkId === c.linkId) === i)
    .sort((a, b) => a.start - b.start);
  const bars = groupsOf(seq.layers ?? [], seq.fps).filter((b) => b.layers[0]!.part === path);
  return (
    <>
      <Head picture={<Group size={18} />} name={path} detail={`Group, ${tenths(part.start, seq.fps)} to ${tenths(part.end, seq.fps)}`}>
        <More name={path}>
          <MenuItem icon={<Trash2 size={16} />} danger keys="Del" reason={part.locked ? "It’s locked." : null} onClick={() => void removePart(api, part)}>
            Delete all of it
          </MenuItem>
        </More>
      </Head>
      <Main>
        <PropertyRow label="Name">
          <NameField key={path} seq={seq} path={path} disabled={part.locked} />
        </PropertyRow>
        <PropertyRow wide label="Hide it">
          <Switch label="Hide it" title="Its sound is silent then too" checked={part.hidden} onChange={(on) => setPart(api, part, "hidden", on)} />
        </PropertyRow>
        <PropertyRow wide label="Lock it">
          <Switch label="Lock it" checked={part.locked} onChange={(on) => setPart(api, part, "locked", on)} />
        </PropertyRow>
        <FollowsRow project={project} of={seq.layerGroups?.find((g) => g.path === path)?.follows} />
        <PropertyRow label="">
          <Button title={`Everything stays where it is  ${keyLabel("Ctrl+Shift+G")}`} disabled={part.locked} onClick={() => void takeApart(api, path)}>
            Ungroup
          </Button>
        </PropertyRow>
      </Main>
      <Fold id="inside" title="Inside" state={String(part.count)}>
        <Items label="Inside">
          {clips.map((c) => {
            const { kind, Icon } = clipKind(project, c);
            const pair = withLinked(seq, [c.id]);
            return <Item key={c.id} icon={<Icon size={15} aria-hidden />} name={clipName(media, c, "Clip")} detail={pair.length > 1 ? `${kind} with sound` : kind} onClick={go(() => api.getState().selectClips(pair))} />;
          })}
          {bars.map((b) => (
            <Item key={b.key} icon={<LayerIcon of={mainly(b.layers)} size={15} />} name={b.label} detail={whatMainly(b.layers)} onClick={go(() => api.getState().selectLayers(b.layers.map((l) => l.id), b.key))} />
          ))}
          {part.cues.map((c) => (
            <Item key={c.id} icon={<Captions size={15} aria-hidden />} name={c.text} detail="Caption" onClick={go(() => api.getState().selectCue(c.id))} />
          ))}
        </Items>
      </Fold>
    </>
  );
}

function NameField({ seq, path, disabled }: { seq: Sequence; path: string; disabled: boolean }) {
  const api = useEditorApi();
  const draft = useDraft<string, string>(
    path,
    (text, shown) => {
      const name = text.trim();
      if (!name || name === shown) return null;
      const why = nameProblem(seq, name, shown);
      return why ? { why } : { value: name };
    },
    (name) => renamePart(api, path, name),
  );
  return (
    <TextField
      label="Name"
      value={draft.text ?? path}
      why={draft.why}
      disabled={disabled}
      onChange={(e) => draft.type(e.currentTarget.value)}
      onKeyDown={(e) => {
        if (e.key === "Enter" && isTheirs(e)) e.currentTarget.blur();
        if (e.key === "Escape" && isTheirs(e)) draft.drop();
      }}
      onBlur={draft.commit}
    />
  );
}
